//! Releases: the names of their files, industry's own key, and `bootstrap`.
//! The check of a signature with a given key is provision's, and its tests
//! are there (provision's tests/it/release.rs).

use crate::common::line;
use crate::host_upgrade::{pinned_members, release_members, release_package};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use industry_host::{PUBLIC_KEY, adapter, verify};
use industry_host::{bootstrap_install_steps as install_steps, init_command};
use provision::layout::{
    annex_files, annex_requires, arch, files, is_key, tehas_front, tehas_tarball,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

#[test]
fn arch_maps_uname() {
    assert_eq!(arch("x86_64\n").unwrap(), "x86_64");
    assert_eq!(arch("aarch64").unwrap(), "aarch64");
    assert_eq!(arch("arm64").unwrap(), "aarch64");
    assert!(arch("riscv64").is_err());
}

#[test]
fn files_follow_the_release_names() {
    assert_eq!(
        files("v0.2.0", "aarch64"),
        [
            "industry-v0.2.0-linux-aarch64.tar.gz",
            "industry-v0.2.0-linux-aarch64.tar.gz.sha256",
            "industry-v0.2.0-linux-aarch64.tar.gz.minisig",
        ]
    );
}

#[test]
fn tehas_s_files_follow_its_release_names() {
    assert_eq!(tehas_tarball("v2.1.0"), "tehas-v2.1.0-linux-x86_64.tar.gz");
    assert_eq!(tehas_front("v2.1.0"), "tehas-front-v2.1.0-linux-x86_64");
}

#[test]
fn the_release_key_is_not_the_test_key() {
    let e = verify(
        fixture("release.txt").as_bytes(),
        &fixture("release.txt.minisig"),
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    );
    assert!(
        e.is_err(),
        "a file signed by the test key passes only with the test key"
    );
}

/// The key `verify` holds a release to reads as a minisign public key.
#[test]
fn the_release_key_is_a_key() {
    assert!(is_key(PUBLIC_KEY));
}

/// The signing step of the release workflow gates on the check's own
/// status and not on the match of the trusted comment alone: the check
/// of each signature with the key in the tree stands apart from the
/// `grep -Fqx` that reads the comment. Piped into the match, a check
/// that fails speaks nothing, and its silence reads as no comment: the
/// step could then sign on past a file it never vouched for.
#[test]
fn the_signing_step_gates_on_the_check_and_not_on_the_match_alone() {
    let flow = repo_file(".github/workflows/release.yml");
    assert!(
        flow.contains("minisign -V -p deploy/minisign.pub -m \"$f\""),
        "the signing step does not check each file with the key in the tree"
    );
    assert!(
        flow.contains("grep -Fqx \"Trusted comment: $word $TAG $name\""),
        "the signing step does not match the trusted comment whole"
    );
    for l in flow.lines() {
        let l = l.trim();
        assert!(
            !(l.contains("minisign -V") && l.contains("grep -Fqx")),
            "the signing step pipes the check into the match, so a failed check reads as no match: {l}"
        );
    }
}

/// When the proofs are passed over: for an alpha and a beta tag alone.
const PROOFS_IF: &str =
    "${{ !contains(github.ref_name, '-alpha.') && !contains(github.ref_name, '-beta.') }}";
/// When the release runs. `!cancelled()` takes the place of the success()
/// that GitHub puts before a condition without a status function, which
/// a skipped job does not meet, so the success of the gate, of the build and of
/// the hops is asked for by name.
const RELEASE_IF: &str = "${{ !cancelled() && needs.gate.result == 'success' && needs.build.result == 'success' && needs.hops.result == 'success' && (needs.proofs.result == 'success' || (needs.proofs.result == 'skipped' && (contains(github.ref_name, '-alpha.') || contains(github.ref_name, '-beta.')))) }}";

/// The lines that run the proofs, each whole: every crate named is proved,
/// with every feature, none is missed without a word, and a red proof is
/// the end of the step.
const PROOFS_RUN: [&str; 7] = [
    "args=(--all-features)",
    r#"for crate in $KANI_CRATES; do args+=("--package=$crate"); done"#,
    r##"cargo kani "${args[@]}" list --format json"##,
    r##"found=$(tr -d '[:space:]' <kani-list.json | grep -oE '"standard-harnesses":[0-9]+' | cut -d: -f2)"##,
    r##"held=$(grep -rhE '^[[:space:]]*#\[kani::proof' --include='*.rs' crates | wc -l)"##,
    r##"[ "$held" -gt 0 ] && [ "$found" = "$held" ] ||"##,
    r##"cargo kani "${args[@]}" --output-format=terse"##,
];

/// What stands wrong between the job `release` of a workflow and the jobs
/// `proofs`, `gate`, `build` and `hops` before it: each condition is held whole, since a word more or less in
/// it releases without proofs, or releases nothing.
fn gate_faults(flow: &str) -> Vec<String> {
    let jobs = workflow_jobs(flow);
    let lines = |name: &str| -> Vec<&str> {
        jobs.iter()
            .filter(|(n, _)| n == name)
            .flat_map(|(_, b)| b.lines())
            .collect()
    };
    let (proofs, release) = (lines("proofs"), lines("release"));
    let mut faults = Vec::new();
    if !release.contains(&"    needs: [proofs, gate, build, hops]") {
        let of = "the proofs, the gate, the build and the hops";
        faults.push(format!("the release job does not need {of}"));
    }
    for (job, body, want) in [
        ("proofs", &proofs, PROOFS_IF),
        ("release", &release, RELEASE_IF),
    ] {
        let held: Vec<&str> = body
            .iter()
            .filter_map(|l| l.strip_prefix("    if: "))
            .collect();
        if held != [want] {
            faults.push(format!(
                "the {job} job runs when {held:?}, not when {want:?}"
            ));
        }
    }
    for line in PROOFS_RUN {
        if !proofs.iter().any(|l| l.trim() == line) {
            faults.push(format!("the proofs job does not hold the line {line:?}"));
        }
    }
    if proofs
        .iter()
        .any(|l| l.trim().starts_with("continue-on-error"))
    {
        faults.push("a failed proof does not fail the proofs job".to_owned());
    }
    faults
}

/// std4 repository section 7 releases a candidate and a final only when
/// every Kani proof passed on that exact commit: the workflow holds a
/// `proofs` job that `release` needs, `release` runs on the proofs'
/// success and on their being passed over (an alpha and a beta) alone,
/// and the job names every crate that holds a `#[kani::proof]` harness.
/// A crate that gains a proof the job does not run fails here, and so
/// does a release that no longer needs the job.
#[test]
fn the_release_is_gated_on_the_kani_proofs() {
    let flow = repo_file(".github/workflows/release.yml");
    let body = |name: &str| {
        workflow_jobs(&flow)
            .into_iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("release.yml has no {name} job"))
            .1
    };
    let proofs = body("proofs");

    assert_eq!(gate_faults(&flow), Vec::<String>::new());
    // Each change that would release a candidate on red or unrun proofs,
    // any tag on a red gate, build or hop, or no alpha and beta at all, is told.
    for (from, to) in [
        ("    needs: [proofs, gate, build, hops]\n", ""),
        ("[proofs, gate, build, hops]", "[proofs, build, hops]"),
        ("[proofs, gate, build, hops]", "[proofs, gate, build]"),
        ("needs.gate.result == 'success' && ", ""),
        ("needs.build.result == 'success' && ", ""),
        ("needs.hops.result == 'success' && ", ""),
        ("--output-format=terse\n", "--output-format=terse || true\n"),
        ("          cargo kani \"", "          # cargo kani \""),
        ("!cancelled() && needs", "needs"),
        ("!cancelled() && needs", "always() || needs"),
        (
            "'success' ||",
            "'success' || needs.proofs.result == 'failure' ||",
        ),
        ("'skipped' && (", "'skipped' || ("),
        (
            "    permissions:\n      contents: read",
            "    continue-on-error: true\n    permissions:\n      contents: read",
        ),
        ("[ \"$held\" -gt 0 ] && ", ""),
        (
            "    if: PROOFS",
            "    if: PROOFS && !contains(github.ref_name, '-rc.')",
        ),
    ] {
        let (from, to) = (
            from.replace("PROOFS", PROOFS_IF),
            to.replace("PROOFS", PROOFS_IF),
        );
        let changed = flow.replacen(&from, &to, 1);
        assert_ne!(changed, flow, "the workflow no longer holds {from:?}");
        assert!(
            !gate_faults(&changed).is_empty(),
            "not told: {from:?} to {to:?}"
        );
    }

    // The job runs the proofs of every crate that holds one.
    let named: Vec<String> = proofs
        .lines()
        .find_map(|l| l.trim().strip_prefix("KANI_CRATES: "))
        .map(|l| l.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_else(|| panic!("the proofs job names no crates to prove"));
    assert_eq!(
        named,
        crates_with_kani_proofs(),
        "the proofs job must run the proofs of every crate that holds one"
    );

    // The form: the tag reaches the job through the environment, never
    // interpolated into a run line; the checkout keeps no credentials;
    // the job reads the repository and nothing more; no secret stands in
    // it; Kani is pinned and its bundle checked before setup takes it.
    for l in proofs.lines().filter(|l| l.contains("${{")) {
        let l = l.trim();
        assert!(
            l.starts_with("if:") || l.starts_with("TAG:"),
            "the tag is interpolated where the environment should carry it: {l}"
        );
    }
    assert!(
        proofs.contains("persist-credentials: false"),
        "the proofs checkout keeps its credentials"
    );
    assert!(
        proofs.contains("contents: read"),
        "the proofs job asks for more than reading the repository"
    );
    assert!(
        !proofs.contains("secrets."),
        "the proofs job names a secret"
    );
    assert!(
        proofs.contains("KANI_VERSION:")
            && proofs.contains("KANI_BUNDLE_SHA256:")
            && proofs.contains("sha256sum -c -"),
        "Kani is not pinned, or its bundle is not checked"
    );
    assert!(
        proofs.contains("-alpha.") && proofs.contains("-beta."),
        "the proofs job does not name the tags it passes over"
    );
}

/// The jobs of a workflow: each job's name and its body, the lines
/// between its name and the next job at the same indentation.
fn workflow_jobs(flow: &str) -> Vec<(String, String)> {
    let mut jobs: Vec<(String, String)> = Vec::new();
    let mut in_jobs = false;
    for line in flow.lines() {
        if line == "jobs:" {
            in_jobs = true;
            continue;
        }
        if !in_jobs {
            continue;
        }
        if !line.starts_with(' ') && !line.is_empty() {
            break;
        }
        if line.starts_with("  ")
            && !line.starts_with("   ")
            && line.ends_with(':')
            && !line[2..].contains(' ')
        {
            jobs.push((line.trim_end_matches(':').trim().to_owned(), String::new()));
        } else if let Some((_, body)) = jobs.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    jobs
}

/// The workspace crates that hold a `#[kani::proof]` harness, by the name
/// `--package=` takes: a crate that gains one without joining the
/// workflow's `KANI_CRATES` shows up here and not there.
fn crates_with_kani_proofs() -> Vec<String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&crates).unwrap() {
        let dir = entry.unwrap().path();
        if !dir.join("Cargo.toml").is_file() {
            continue;
        }
        if holds_kani_proof(&dir) {
            let name = dir.file_name().unwrap().to_str().unwrap().to_owned();
            found.push(name);
        }
    }
    found.sort();
    found
}

/// Whether any Rust file under `dir` carries a `#[kani::proof]` harness.
fn holds_kani_proof(dir: &Path) -> bool {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            if holds_kani_proof(&path) {
                return true;
            }
        } else if path.extension().is_some_and(|e| e == "rs")
            // The attribute on a line of its own, as kani takes it: a file
            // only naming it in prose or in a string is not a harness.
            && std::fs::read_to_string(&path).is_ok_and(|t| {
                t.lines().any(|l| l.trim_start().starts_with("#[kani::proof"))
            })
        {
            return true;
        }
    }
    false
}

/// The line of the build job that runs the count of lines that still
/// name GitHub, whole: the counter of the tag's own commit, read from git
/// alone, in its gate mode (decisions 381 and 384).
const COUNT_GATE: &str = "python3 -I scripts/riphub-count.py --commit HEAD --gate";

/// Words of a step's code that build or publish: the count gate runs before
/// the first step that holds one.
const BUILDS_OR_PUBLISHES: [&str; 6] = [
    "cargo ",
    "scripts/verify.sh",
    "scripts/pack-release",
    "minisign -S",
    "--aws-sigv4",
    "-X POST",
];

/// The steps of a job's body, each with its lines, in their order.
fn job_steps(body: &str) -> Vec<String> {
    let mut steps: Vec<String> = Vec::new();
    for line in body.lines() {
        if line.starts_with("      - ") {
            steps.push(String::new());
        }
        if let Some(step) = steps.last_mut() {
            step.push_str(line);
            step.push('\n');
        }
    }
    steps
}

/// A step's lines without its comments.
fn step_code(step: &str) -> String {
    step.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// The script of a step's `run: |`, its indentation taken off.
fn step_script(step: &str) -> Option<String> {
    let mut lines = step.lines().skip_while(|l| l.trim() != "run: |");
    lines.next()?;
    let script: String = lines
        .take_while(|l| l.is_empty() || l.starts_with("          "))
        .map(|l| format!("{}\n", l.get(10..).unwrap_or("")))
        .collect();
    (!script.trim().is_empty()).then_some(script)
}

/// The count step's script run as the runner runs it (bash with -e and
/// pipefail) for `tag`, with a python3 on the PATH that prints a refusal
/// and answers `rc`: whether it passed, the arguments python3 was given,
/// and what it printed.
fn run_count_step(at: &Path, script: &str, tag: &str, rc: u8) -> (bool, Option<String>, String) {
    let bin = at.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let python = bin.join("python3");
    std::fs::write(
        &python,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >\"$LAW_CALLS\"\n\
         [ \"$LAW_RC\" = 0 ] || echo \"package crates/law counts 1 and has no row\"\n\
         exit \"$LAW_RC\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
    let file = at.join("step.sh");
    std::fs::write(&file, script).unwrap();
    let calls = at.join("calls");
    let _ = std::fs::remove_file(&calls);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = std::process::Command::new("bash")
        .args(["--noprofile", "--norc", "-eo", "pipefail"])
        .arg(&file)
        .env("PATH", path)
        .env("TAG", tag)
        .env("LAW_RC", rc.to_string())
        .env("LAW_CALLS", &calls)
        .output()
        .unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    let args = std::fs::read_to_string(&calls)
        .ok()
        .map(|a| a.trim_end().to_owned());
    (out.status.success(), args, said)
}

/// What stands wrong with the count gate of the build job: it runs after
/// the checkout and before the first step that builds or publishes, with
/// no condition of its own that could pass it over and no way to go on past
/// a refusal; for a candidate and a final it runs the counter on the tag's
/// commit and fails on any refusal, printing it, and for an alpha and a
/// beta it runs nothing and says so.
fn count_gate_faults(at: &Path, flow: &str) -> Vec<String> {
    let Some((_, build)) = workflow_jobs(flow).into_iter().find(|(n, _)| n == "build") else {
        return vec!["release.yml has no build job".to_owned()];
    };
    let steps = job_steps(&build);
    let Some(gate) = steps
        .iter()
        .position(|s| step_code(s).lines().any(|l| l.contains(COUNT_GATE)))
    else {
        return vec![format!("the build job does not run {COUNT_GATE:?}")];
    };
    let mut faults = Vec::new();
    if !steps[..gate]
        .iter()
        .any(|s| s.contains("uses: actions/checkout@"))
    {
        faults.push("the count gate runs before the checkout".to_owned());
    }
    if let Some(first) = steps
        .iter()
        .position(|s| BUILDS_OR_PUBLISHES.iter().any(|w| step_code(s).contains(w)))
        && first <= gate
    {
        faults.push(format!(
            "the count gate runs at or after a step that builds or publishes:\n{}",
            steps[first]
        ));
    }
    let step = &steps[gate];
    for key in ["if:", "continue-on-error:"] {
        if step_code(step)
            .lines()
            .any(|l| l.trim_start().trim_start_matches("- ").starts_with(key))
        {
            faults.push(format!("the count gate's step has its own {key}"));
        }
    }
    if step.contains("${{") {
        faults.push(
            "the count gate's step interpolates where the environment should carry the tag"
                .to_owned(),
        );
    }
    let Some(script) = step_script(step) else {
        faults.push("the count gate's step has no run: | script".to_owned());
        return faults;
    };
    for tag in ["v9.9.9-alpha.1", "v9.9.9-beta.2"] {
        let (ok, args, said) = run_count_step(at, &script, tag, 1);
        if !ok || args.is_some() || said.trim().is_empty() {
            faults.push(format!(
                "for {tag} the count gate does not pass over in a word: passed {ok}, counter {args:?}, said {said:?}"
            ));
        }
    }
    for tag in ["v9.9.9-rc.1", "v9.9.9"] {
        let want = Some(COUNT_GATE.strip_prefix("python3 ").unwrap().to_owned());
        let (ok, args, said) = run_count_step(at, &script, tag, 1);
        if ok || args != want || !said.contains("package crates/law counts 1 and has no row") {
            faults.push(format!(
                "for {tag} a refusal does not fail the count gate, printed: passed {ok}, counter {args:?}, said {said:?}"
            ));
        }
        let (ok, _, said) = run_count_step(at, &script, tag, 2);
        if ok {
            faults.push(format!(
                "for {tag} a counter that cannot measure passes the count gate: {said:?}"
            ));
        }
        let (ok, args, said) = run_count_step(at, &script, tag, 0);
        if !ok || args != want {
            faults.push(format!(
                "for {tag} a count that holds does not pass the count gate: counter {args:?}, said {said:?}"
            ));
        }
    }
    faults
}

/// Decisions 381 and 384: a candidate and a final are released only when
/// the count of lines that still name GitHub holds on the tag's commit.
/// The build job runs scripts/riphub-count.py in its gate mode for an
/// rc and a final tag, after the checkout and before anything is built,
/// and fails on a refusal, and nothing is released without that job; for an alpha and a beta it runs
/// nothing, since it would refuse there, and says so.
#[test]
fn the_release_of_a_candidate_and_a_final_is_gated_on_the_count() {
    let flow = repo_file(".github/workflows/release.yml");
    let at = testing::TestDir::new("industry-count-gate");
    assert_eq!(count_gate_faults(&at, &flow), Vec::<String>::new());
    let step_of = |flow: &str| {
        let (_, build) = workflow_jobs(flow)
            .into_iter()
            .find(|(n, _)| n == "build")
            .unwrap();
        job_steps(&build)
            .into_iter()
            .find(|s| s.contains(COUNT_GATE))
            .unwrap()
    };
    let step = step_of(&flow);
    let the_build = "      - name: build both architectures, static\n";
    // Each change that would release a candidate or a final past a refused
    // count, or would refuse every alpha and beta, is told.
    let moved_after_the_build = {
        let without = flow.replacen(&step, "", 1);
        let at_build = without.find(the_build).unwrap();
        let end = at_build
            + the_build.len()
            + without[at_build + the_build.len()..]
                .find("      - ")
                .unwrap();
        format!("{}{}{}", &without[..end], step, &without[end..])
    };
    let mut changes: Vec<(String, String)> = vec![
        ("without the step".to_owned(), flow.replacen(&step, "", 1)),
        ("after the build".to_owned(), moved_after_the_build),
    ];
    for (from, to) in [
        (
            "--commit HEAD --gate; then",
            "--commit HEAD --gate || true; then",
        ),
        ("                exit 1\n", ""),
        ("*-alpha.* | *-beta.*)", "*-alpha.* | *-beta.* | *-rc.*)"),
        ("*-alpha.* | *-beta.*)", "*-alpha.*)"),
        ("*-alpha.* | *-beta.*)", "*-beta.*)"),
        ("*-alpha.* | *-beta.*)", "*-none.*)"),
        (
            "        run: |\n          case $TAG",
            "        continue-on-error: true\n        run: |\n          case $TAG",
        ),
        (
            "        run: |\n          case $TAG",
            "        if: ${{ !contains(github.ref_name, '-rc.') }}\n        run: |\n          case $TAG",
        ),
    ] {
        assert!(
            step.contains(from),
            "the count step no longer holds {from:?}"
        );
        let changed = flow.replacen(&step, &step.replacen(from, to, 1), 1);
        changes.push((format!("{from:?} to {to:?}"), changed));
    }
    for (what, changed) in changes {
        assert_ne!(changed, flow, "{what} changes nothing");
        assert!(
            !count_gate_faults(&at, &changed).is_empty(),
            "not told: {what}"
        );
    }
}

#[test]
fn obeya_files_follow_its_release_names() {
    assert_eq!(
        annex_files("tehas-obeya", "v0.1.0", "x86_64"),
        [
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz",
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz.sha256",
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz.minisig",
        ]
    );
}

/// One declaration per tag, not per architecture: the file Obeya's release
/// workflow writes from `tehas-obeya requires --json`, and its signature.
#[test]
fn obeya_requires_follow_its_release_names() {
    assert_eq!(
        annex_requires("tehas-obeya", "v0.1.0"),
        [
            "tehas-obeya-v0.1.0-requires.json",
            "tehas-obeya-v0.1.0-requires.json.minisig",
        ]
    );
}

#[test]
fn bootstrap_never_puts_a_secret_in_argv() {
    let steps = install_steps(
        "root@factory-host",
        "v0.2.0",
        "x86_64",
        Path::new("/tmp/d"),
        &industry_host::host_programs().unwrap(),
        None,
    );
    for s in &steps {
        assert!(s.env.is_empty() && s.stdin.is_none(), "{}", s.what);
        assert!(
            !line(s).args.iter().any(|a| a.contains("TOKEN")),
            "{}",
            s.what
        );
    }
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect();
    assert_eq!(
        lines,
        [
            "scp -q /tmp/d/industry-v0.2.0-linux-x86_64.tar.gz root@factory-host:/tmp/industry-v0.2.0.tar.gz",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v0.2.0.tar.gz -C /usr/local/bin \
             industry industry-gateway industry-workshop industry-mcp industry-millwright \
             industry-interface industry-adapter-files",
            "ssh root@factory-host sudo install -d -m 0755 /usr/local/share/industry",
            "ssh root@factory-host sudo rm -rf /usr/local/share/industry/skills",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v0.2.0.tar.gz -C /usr/local/share/industry skills",
            "ssh root@factory-host rm -f /tmp/industry-v0.2.0.tar.gz",
        ]
    );
}

#[test]
fn bootstrap_runs_init_on_a_terminal() {
    assert_eq!(
        init_command("root@factory-host", None).join(" "),
        "-t root@factory-host sudo /usr/local/bin/industry init"
    );
    assert_eq!(
        init_command("root@factory-host", Some("/tmp/industry-preseed.toml")).join(" "),
        "-t root@factory-host sudo /usr/local/bin/industry init --preseed /tmp/industry-preseed.toml"
    );
    let with = install_steps(
        "root@factory-host",
        "v0.2.0",
        "x86_64",
        Path::new("/tmp/d"),
        &industry_host::host_programs().unwrap(),
        Some(Path::new("answers.toml")),
    );
    assert!(with.iter().any(|s| line(s).args.join(" ")
        == "-q answers.toml root@factory-host:/tmp/industry-preseed.toml"));
}

/// A file of the repository, from this crate.
fn repo_file(path: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path),
    )
    .unwrap()
}

fn sorted(names: impl IntoIterator<Item = impl Into<String>>) -> Vec<String> {
    let mut v: Vec<String> = names.into_iter().map(Into::into).collect();
    v.sort();
    v
}

#[test]
fn the_release_programs_list_reads_and_names_each_program_once() {
    let programs = industry_host::programs().unwrap();
    let names = sorted(programs.iter().map(|(p, _)| *p));
    let mut unique = names.clone();
    unique.dedup();
    assert_eq!(names, unique, "a program named twice");
    assert!(programs.iter().any(|(p, _)| *p == "industry"));
}

/// The upgrade puts in place every program of the release a host runs, and
/// no other: a program packed for a host is never left out of an upgrade.
#[test]
fn the_upgrade_puts_in_place_the_programs_the_release_gives_a_host() {
    assert_eq!(
        sorted(industry_host::upgrade::programs().unwrap()),
        sorted(industry_host::host_programs().unwrap()),
    );
}

/// The packer stages each program of the list, by the name the list gives.
#[test]
fn the_packer_stages_the_programs_of_the_list() {
    let script = repo_file("scripts/pack-release.sh");
    let staged = script.lines().filter_map(|l| {
        let l = l.trim();
        l.starts_with("install -m 0755 ")
            .then(|| l.rsplit_once("\"$stage/")?.1.strip_suffix('"'))
            .flatten()
    });
    // The pack carries one member of its own beside the programs of the
    // list: the front its pin names, under libexec/front. It stands here
    // alone, and the list stays whole beside it.
    let (fronts, staged): (Vec<_>, Vec<_>) = staged.partition(|s| s.starts_with("libexec/front/"));
    assert_eq!(
        fronts,
        ["libexec/front/tehas-front"],
        "the pack stages the front once"
    );
    let staged = sorted(staged);
    let listed = sorted(
        industry_host::programs()
            .unwrap()
            .into_iter()
            .map(|(p, _)| p),
    );
    assert_eq!(staged, listed);
    assert!(
        script.contains("crates/industry/src/release-programs"),
        "the packer reads the list it packs by"
    );
}

/// `deploy/install` runs on a host before industry is there, so it carries
/// its own copy of the host's programs: this holds it to the list.
#[test]
fn the_install_script_installs_the_programs_of_a_host() {
    let install = repo_file("deploy/install");
    let line = install
        .lines()
        .find_map(|l| l.strip_prefix("PROGRAMS=\""))
        .and_then(|l| l.strip_suffix('"'))
        .expect("a PROGRAMS line in deploy/install");
    assert_eq!(line, industry_host::host_programs().unwrap().join(" "));
}

/// The programs the host's own code runs or pushes into the workshop's
/// container from the host are programs the release gives a host: a name
/// added there and not to the list would be neither installed nor upgraded.
#[test]
fn the_programs_the_host_runs_are_in_the_list() {
    let host = industry_host::host_programs().unwrap();
    for p in service_containers::workshop::PROGRAMS
        .iter()
        .chain([&service_containers::workshop::PROGRAM])
    {
        assert!(host.contains(p), "{p} is not a host program of the list");
    }
}

/// The release builds the crate of each program it gives the packer, and gives
/// them in the packer's order.
#[test]
fn the_release_builds_and_packs_each_program_in_order() {
    let script = repo_file("scripts/pack-release.sh");
    let staged: Vec<&str> = script
        .lines()
        .filter_map(|l| {
            let l = l.strip_prefix("install -m 0755 \"$")?;
            l.rsplit_once("\"$stage/")?.1.strip_suffix('"')
        })
        .filter(|p| *p != "industry-wizard")
        .collect();
    let release = repo_file(".github/workflows/release.yml");
    let given: Vec<&str> = release
        .split("\"$bin/")
        .skip(1)
        .filter_map(|rest| rest.split_once('"').map(|(p, _)| p))
        .collect();
    assert_eq!(given, staged);
    let build = release.lines().find(|l| l.contains(" -p industry -p "));
    let built: Vec<&str> = build.expect("the build").split_whitespace().collect();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let manifests: Vec<String> = std::fs::read_dir(crates)
        .unwrap()
        .filter_map(|c| std::fs::read_to_string(c.unwrap().path().join("Cargo.toml")).ok())
        .collect();
    for program in staged {
        // The one crate that names no program has its own name.
        let named = format!("name = \"{program}\"");
        let krate = manifests
            .iter()
            .find(|m| m.lines().any(|l| l == named))
            .unwrap_or_else(|| panic!("no crate has {program}"));
        let name = krate.lines().find_map(|l| l.strip_prefix("name = \""));
        let name = name.unwrap().trim_end_matches('"');
        assert!(
            built.windows(2).any(|w| w == ["-p", name]),
            "{name} is not built"
        );
    }
}

/// The programs of 2.0.2's list that its upgrade puts on a host, in order.
pub fn host_programs_of_2_0() -> Vec<String> {
    fixture("release-programs-2.0")
        .lines()
        .filter_map(|l| l.strip_suffix(" host"))
        .map(str::to_owned)
        .collect()
}

/// The upgrade of 2.0 installs every host program its own list names from
/// the release it moves to, and stops when one is not there (#2868).
#[test]
fn the_release_carries_every_host_program_of_the_last_2_0_release() {
    let packed: Vec<&str> = industry_host::programs()
        .unwrap()
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    let of_2_0 = host_programs_of_2_0();
    assert!(of_2_0.iter().any(|p| p == "industry"), "{of_2_0:?}");
    for p in of_2_0 {
        assert!(
            packed.contains(&p.as_str()),
            "{p} is not in the release, and an upgrade from 2.0 installs it"
        );
    }
}

/// A stub of a program that is gone is in the release and on no host:
/// neither installed nor upgraded, and taken away where an older industry
/// put it.
#[test]
fn a_program_that_is_gone_is_no_hosts() {
    let gone: Vec<&str> = industry_host::programs()
        .unwrap()
        .into_iter()
        .filter(|(_, g)| *g == industry_host::Goes::Gone)
        .map(|(p, _)| p)
        .collect();
    assert_eq!(gone, ["industry-wizard"]);
    let host = industry_host::host_programs().unwrap();
    let r = testing::TestDir::new("industry-gone");
    let l = provision::layout::Layout::under(&r);
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in gone {
        assert!(!host.contains(&p), "{p}");
        std::fs::write(l.bin().join(p), "a stub").unwrap();
        industry_host::init::take_away_left_behind(&l, &host, &mut |_| {});
        assert!(!l.bin().join(p).exists(), "{p} stays on the host");
    }
}

/// The adapter hosts: the rows, the identifiers, the certificates, the rows
/// file, the order `init` stands them in, the units, what the check says,
/// and the pack's one tar.
mod adapter_hosts {
    use super::*;
    use crate::common;
    use industry_host::adapter::{RowEntry, read_rows};
    use provision::layout::Layout;
    use provision::{GuestPath, MachineName, Service, Target};
    use settings::view::Place;

    use testing::copy_tree as copy;

    /// The example's settings under a folder of their own, every factory at
    /// `tag`.
    fn example(
        what: &str,
        tag: &str,
    ) -> (testing::TestDir, std::path::PathBuf, settings::Settings) {
        let d = testing::TestDir::new(what);
        let at = d.path().join("settings");
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
            &at,
        );
        for f in std::fs::read_dir(at.join("factories")).unwrap() {
            let dir = f.unwrap().path();
            let toml = dir.join("factory.toml");
            let text = std::fs::read_to_string(&toml).unwrap();
            let text: String = text
                .lines()
                .filter(|l| !l.starts_with("tag ="))
                .map(|l| format!("{l}\n"))
                .collect();
            std::fs::write(&toml, format!("tag = \"{tag}\"\n{text}")).unwrap();
        }
        let s = match settings::load(&at) {
            Ok(s) => s,
            Err(e) => panic!("the example does not load: {e}"),
        };
        (d, at, s)
    }

    fn named<'a>(settings: &'a str) -> settings::view::Named<'a> {
        settings::view::Named {
            settings,
            backlog: Some("acme/backlog"),
            components: &["acme/components", "acme/parts"],
            code_host: Some("https://github.com/"),
        }
    }

    /// The host's rows are every factory's repository and the settings
    /// repository; the workshop's add the backlog and the components the
    /// caller names, each repository one row, no row twice.
    #[test]
    fn the_rows_hold_the_settings_and_what_the_caller_names() {
        let (_d, _at, s) = example("adapter-rows", "v2.2.0");
        let host =
            settings::view::rows(&s, settings::view::Place::Host, &named("acme/settings")).unwrap();
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        assert_eq!(
            repos,
            ["example-org/acme-web", "acme/settings"],
            "{repos:?}"
        );
        assert!(host.iter().all(|r| r.place == settings::view::Place::Host));
        let work =
            settings::view::rows(&s, settings::view::Place::Workshop, &named("acme/settings"))
                .unwrap();
        let repos: Vec<&str> = work.iter().map(|r| r.repository.as_str()).collect();
        for want in [
            "acme/settings",
            "acme/backlog",
            "acme/components",
            "acme/parts",
        ] {
            assert!(
                repos.contains(&want),
                "{want} is no workshop row: {repos:?}"
            );
        }
        let mut ids: Vec<&str> = work.iter().map(|r| r.id.as_str()).collect();
        let before = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), before, "a repository stands twice");
    }

    /// A row says what it is for. A repository that is several things has one
    /// row, for the first of them, and the settings repository's row says so
    /// whatever else that repository is, at both places.
    #[test]
    fn a_row_says_what_it_is_for() {
        use settings::view::{Named, Place, Purpose, rows};
        let annex = settings::view::annex::OBEYA.repo;
        let (_d, _at, s) = with_files("adapter-row-purposes");
        let of = |place, settings, components: &[&str]| -> Vec<(String, Purpose)> {
            let named = Named {
                settings,
                backlog: Some("acme/backlog"),
                components,
                code_host: Some("https://github.com/"),
            };
            let rows = rows(&s, place, &named).unwrap();
            rows.into_iter()
                .map(|r| (r.repository, r.purpose))
                .collect()
        };
        let want = |rows: &[(&str, Purpose)]| -> Vec<(String, Purpose)> {
            rows.iter().map(|(r, p)| ((*r).to_owned(), *p)).collect()
        };
        let web = "example-org/acme-web";
        assert_eq!(
            of(
                Place::Workshop,
                "acme/settings",
                &["Example-Org/Acme-Web", annex, "acme/parts", "Acme/Settings"]
            ),
            want(&[
                (web, Purpose::Project),
                ("acme/settings", Purpose::Settings),
                (annex, Purpose::Project),
                ("acme/backlog", Purpose::Verbs),
                ("acme/parts", Purpose::Verbs),
            ])
        );
        assert_eq!(
            of(Place::Host, "acme/settings", &["acme/parts"]),
            want(&[
                (web, Purpose::Project),
                ("acme/skills", Purpose::Files),
                ("acme/factories", Purpose::Files),
                (annex, Purpose::Files),
                ("acme/settings", Purpose::Settings),
            ])
        );
        for place in [Place::Host, Place::Workshop] {
            let rows = of(place, "Example-Org/Acme-Web", &[]);
            assert_eq!(rows[0], (web.to_owned(), Purpose::Settings), "{place:?}");
        }
    }

    /// A settings file with `[[skills]]` repositories answers the host's
    /// rows with each of them among the row names, beside the factories'
    /// and the settings': the lent eye of a skills repository mints
    /// through the row of that repository, so a hidden one needs its row.
    #[test]
    fn the_host_rows_hold_the_skills_repositories_too() {
        let (_d, at, _s) = example("adapter-skill-rows", "v2.2.0");
        let toml = at.join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        std::fs::write(
            &toml,
            format!("{text}\n[[skills]]\nrepo = \"acme/skills\"\nref = \"v1.0.0\"\n[[skills]]\nrepo = \"other/more\"\nref = \"v1.0.0\"\n"),
        )
        .unwrap();
        let s = settings::load(&at).expect("the settings with [[skills]] load");
        let host =
            settings::view::rows(&s, settings::view::Place::Host, &named("acme/settings")).unwrap();
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        for want in [
            "example-org/acme-web",
            "acme/settings",
            "acme/skills",
            "other/more",
        ] {
            assert!(repos.contains(&want), "{want} is no host row: {repos:?}");
        }
        assert!(host.iter().all(|r| r.place == settings::view::Place::Host));
        let mut ids: Vec<&str> = host.iter().map(|r| r.id.as_str()).collect();
        let before = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), before, "a repository stands twice");
    }

    /// The host reads the files of a plugin's repository where the plugin is
    /// on for a factory and its address is one of the code host: a repository
    /// of the same name elsewhere is another one, and gets no row.
    #[test]
    fn the_repository_of_a_plugin_that_is_on_is_a_row_of_the_host() {
        let (_d, _at, mut s) = example("adapter-plugin-rows", "v2.2.0");
        let plugin = |name: &str, repo: &str, factories: &[&str]| settings::Plugin {
            name: name.to_owned(),
            repo: repo.to_owned(),
            commit: "1".repeat(40),
            ceiling: "view".to_owned(),
            version: None,
            grants: Some("view".to_owned()),
            factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        };
        s.plugins = vec![
            plugin("on", "https://github.com/acme/on", &["acme-web"]),
            plugin("off", "https://github.com/acme/off", &[]),
            plugin(
                "far",
                "https://github.com.example.org/acme/far",
                &["acme-web"],
            ),
        ];
        let rows = |place| settings::view::rows(&s, place, &named("acme/settings")).unwrap();
        let host = rows(settings::view::Place::Host);
        let [web, on, own] = &host[..] else {
            panic!("{host:?}");
        };
        assert_eq!(
            [&web.repository, &on.repository, &own.repository],
            ["example-org/acme-web", "acme/on", "acme/settings"]
        );
        assert!(on.files && !web.files);
        assert_eq!(on.purpose, settings::view::Purpose::Files);
        let work = rows(settings::view::Place::Workshop);
        assert!(!work.iter().any(|r| r.repository == "acme/on"), "{work:?}");
    }

    /// `init` itself makes that row stand on a host.
    #[test]
    fn init_makes_the_row_of_a_plugin_that_is_on() {
        let (d, at, _s) = example("adapter-plugin-init", "v2.2.0");
        let toml = at.join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let entry = format!(
            "\n[[plugin]]\nname = \"on\"\nrepo = \"https://github.com/acme/on\"\ncommit = \"{}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n",
            "1".repeat(40)
        );
        std::fs::write(&toml, text + &entry).unwrap();
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let a = provision::layout::Answers {
            settings_url: "git@github.com:acme/settings.git".to_owned(),
            settings_dir: None,
            names: None,
        };
        provision::layout::save(&l, &a).unwrap();
        let h = common::Host::default();
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        h.answer("systemctl is-enabled", 1, "");
        industry_host::init::units_only(&h, &l, None, &mut |_| {}).unwrap();
        let rows = std::fs::read_to_string(industry_host::adapter::rows_file(&l)).unwrap();
        assert!(rows.contains("acme/on"), "{rows}");
    }

    /// The example's settings with a private skills repository, skills in
    /// the factory's own repository, a release repository of their own and
    /// Obeya.
    fn with_files(what: &str) -> (testing::TestDir, std::path::PathBuf, settings::Settings) {
        let (d, at, _s) = example(what, "v2.2.0");
        let toml = at.join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let text = text
            .replacen(
                "[backend]\n",
                "[backend]\nrelease_repo = \"acme/factories\"\n",
                1,
            )
            .replace(
                "\nservers = []\n",
                "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
            );
        let mut more = String::new();
        for repo in ["acme/skills", "Example-Org/Acme-Web"] {
            more.push_str(&format!(
                "\n[[skills]]\nrepo = \"{repo}\"\nref = \"v1.0.0\"\n"
            ));
        }
        more.push_str(
            "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
             \n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
        );
        std::fs::write(&toml, format!("{text}{more}")).unwrap();
        // The workshop reads the factory's settings for the chat from it.
        std::fs::write(at.join("factories/acme-web/millwright.env"), "").unwrap();
        let s = settings::load(&at).unwrap_or_else(|e| panic!("the settings load: {e}"));
        (d, at, s)
    }

    /// The host has a row for each repository whose files alone it reads:
    /// the skills', the release repository the settings name and the
    /// annex's. tehas's own release repository is public and has none.
    #[test]
    fn the_host_rows_hold_every_repository_whose_files_it_reads() {
        let annex = settings::view::annex::OBEYA.repo;
        let (_d, _at, s) = with_files("adapter-file-rows");
        let host =
            settings::view::rows(&s, settings::view::Place::Host, &named("acme/settings")).unwrap();
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        assert_eq!(
            repos,
            [
                "example-org/acme-web",
                "acme/skills",
                "acme/factories",
                annex,
                "acme/settings"
            ],
            "each once, whatever its spelling"
        );
        assert!(host.iter().all(|r| r.files), "{host:?}");
        // In the workshop the settings repository's alone, the annex's not.
        let work =
            settings::view::rows(&s, settings::view::Place::Workshop, &named("acme/settings"))
                .unwrap();
        let files: Vec<&str> = work
            .iter()
            .filter(|r| r.files)
            .map(|r| r.repository.as_str())
            .collect();
        assert_eq!(files, ["acme/settings"]);
        // The release repository that no settings name is tehas's own, public.
        let (_d, _at, plain) = example("adapter-file-rows-none", "v2.2.0");
        let host =
            settings::view::rows(&plain, settings::view::Place::Host, &named("acme/settings"))
                .unwrap();
        let repos: Vec<(&str, bool)> = host
            .iter()
            .map(|r| (r.repository.as_str(), r.files))
            .collect();
        assert_eq!(
            repos,
            [("example-org/acme-web", false), ("acme/settings", true)]
        );
    }

    /// The host of a row may ask the files token where the settings have the
    /// host read that repository's files, a factory's own among them, and
    /// nowhere else.
    #[test]
    fn the_hosts_that_lend_files_are_the_ones_the_settings_name() {
        for (what, all) in [("adapter-lends", true), ("adapter-lends-none", false)] {
            let (d, at, s) = match all {
                true => with_files(what),
                false => example(what, "v2.2.0"),
            };
            let l = Layout::under(&d);
            std::fs::create_dir_all(l.settings()).unwrap();
            copy(&at, &l.settings());
            let h = common::Host::default();
            industry_host::adapter::sync(
                &h,
                &l,
                &s,
                &settings::view::Named {
                    settings: "Acme/Settings",
                    backlog: None,
                    components: &[],
                    code_host: Some("https://github.com/"),
                },
                &common::carried_pin(),
                None,
                &mut |_| {},
            )
            .unwrap();
            let rows = read_rows(&l).unwrap().unwrap().rows;
            assert!(rows.len() >= 2, "{rows:?}");
            for row in rows {
                let unit = l
                    .units()
                    .join(industry_host::adapter::adapter_unit_name(&row.id));
                let text = std::fs::read_to_string(unit).unwrap();
                let lends = text.contains("\nEnvironment=TEHAS_ADAPTER_FOR=files\n");
                let factory = row.repository == "example-org/acme-web";
                assert_eq!(lends, all || !factory, "{}", row.repository);
            }
        }
    }

    /// The same repository at two places is two rows with two identifiers.
    #[test]
    fn one_repository_at_two_places_is_two_rows() {
        let id = settings::view::row_id(settings::view::Place::Host, "acme/settings");
        let other = settings::view::row_id(settings::view::Place::Workshop, "acme/settings");
        assert_ne!(id.as_str(), other.as_str());
    }

    /// The identifier of a row is the first eight lower case hex digits of
    /// the SHA-256 of the place's word, a slash and the lower cased
    /// repository; the credential host's is the same rule over its word.
    #[test]
    fn a_row_identifier_is_eight_hex_of_the_place_and_the_repository() {
        assert_eq!(
            settings::view::row_id(settings::view::Place::Host, "Acme/Repo").as_str(),
            "e304cbd5"
        );
        assert_eq!(
            settings::view::row_id(settings::view::Place::Workshop, "acme/repo").as_str(),
            "22caf8a9"
        );
        assert_eq!(settings::view::credential_row().as_str(), "e265b6f5");
        let id = settings::view::row_id(settings::view::Place::Host, "example-org/acme-web");
        assert_eq!(id.as_str().len(), 8, "{}", id.as_str());
        assert!(
            id.as_str()
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{}",
            id.as_str()
        );
    }

    /// Two spellings of one repository are one row: the rows dedup over
    /// the lower-cased name, as the identifier does, so a factory and the
    /// settings' other spelling of the same repository stand as one row
    /// and two rows of one identifier never come to pass.
    #[test]
    fn two_spellings_of_one_repository_are_one_row() {
        let (_d, _at, s) = example("adapter-twins", "v2.2.0");
        let host = settings::view::rows(
            &s,
            settings::view::Place::Host,
            &named("Example-Org/ACME-Web"),
        )
        .expect("one repository spelled two ways is not two rows");
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        assert_eq!(repos, ["example-org/acme-web"], "{repos:?}");
        assert!(host.iter().all(|r| r.place == settings::view::Place::Host));
    }

    /// A factory and a `[[skills]]` entry that spell one repository in
    /// another case answer the host's rows once: the rows dedup as the
    /// identifier does, over the lower-cased name, so the host does not
    /// stand twice on one identifier and refuse its own init.
    #[test]
    fn a_factory_and_a_skills_entry_of_one_name_are_one_row() {
        let (_d, at, _s) = example("adapter-case-rows", "v2.2.0");
        let env = at.join("factories/acme-web/instance.env");
        let text = std::fs::read_to_string(&env).unwrap();
        std::fs::write(
            &env,
            text.replace("TEHAS_REPO=example-org/acme-web", "TEHAS_REPO=acme/web"),
        )
        .unwrap();
        let toml = at.join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        std::fs::write(
            &toml,
            format!("{text}\n[[skills]]\nrepo = \"Acme/Web\"\nref = \"v1.0.0\"\n"),
        )
        .unwrap();
        let s = settings::load(&at).expect("the settings load");
        let host =
            settings::view::rows(&s, settings::view::Place::Host, &named("acme/settings")).unwrap();
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        assert_eq!(repos, ["acme/web", "acme/settings"], "{repos:?}");
        assert!(host.iter().all(|r| r.place == settings::view::Place::Host));
        let mut ids: Vec<&str> = host.iter().map(|r| r.id.as_str()).collect();
        let before = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), before, "a repository stands twice");
    }

    /// A repository name that is no `owner/name` never becomes a row.
    #[test]
    fn a_name_that_is_no_repository_is_refused() {
        let (_d, _at, s) = example("adapter-noname", "v2.2.0");
        assert!(
            settings::view::rows(&s, settings::view::Place::Host, &named("no-a-name")).is_err(),
            "a name of no owner was taken for a row"
        );
    }

    /// A rows file that does not read keeps the rows it cannot answer for:
    /// the rows on disk stay what they were.
    #[test]
    fn a_rows_file_that_does_not_read_is_refused_as_a_whole() {
        let r = testing::TestDir::new("adapter-rows-read");
        let l = Layout::under(&r);
        let at = industry_host::adapter::rows_file(&l);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, "{\"api\": 1, \"surprise\": true}").unwrap();
        assert!(
            industry_host::adapter::read_rows(&l).is_err(),
            "a file with an unknown key read"
        );
    }

    /// `init` stands the hosts in the recorded order: the program's folder,
    /// the users, the certificates, the directories and records, the rows
    /// file, the units; systemd reads the units once, and only then does a
    /// row get its word.
    #[test]
    fn the_adapter_hosts_stand_in_the_recorded_order() {
        let (d, at, s) = example("adapter-order", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let h = common::Host::default();
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        h.answer("systemctl is-enabled", 1, "");
        let hosts = industry_host::adapter::sync(
            &h,
            &l,
            &s,
            &settings::view::Named {
                settings: "acme/settings",
                backlog: None,
                components: &[],
                code_host: Some("https://github.com/"),
            },
            &common::carried_pin(),
            None,
            &mut |_| {},
        )
        .unwrap();
        let calls: Vec<String> = h.calls.borrow().clone();
        let at_call = |want: &str| {
            calls
                .iter()
                .position(|c| c.starts_with(want))
                .unwrap_or_else(|| panic!("no call starting with {want}: {calls:#?}"))
        };
        let user = at_call("useradd");
        let cert = at_call("sh -c openssl req");
        assert!(user < cert, "a certificate was made before the users");
        assert!(
            industry_host::adapter::rows_file(&l).is_file(),
            "no rows file"
        );
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.rows.len(), 2, "{:?}", doc.rows);
        // One user per row, each with its unit and its drop-in; the sockets'
        // folder is the row's own.
        assert_eq!(h.count("useradd --system"), doc.rows.len());
        for row in &doc.rows {
            assert!(
                l.units()
                    .join(industry_host::adapter::adapter_unit_name(&row.id))
                    .is_file(),
                "no unit for {}",
                row.repository
            );
            assert!(
                l.units()
                    .join(format!(
                        "{}.d",
                        industry_host::adapter::adapter_unit_name(&row.id)
                    ))
                    .is_dir(),
                "no drop-in for {}",
                row.repository
            );
        }
        // The rows' word is only ever systemd's, on the unit's own name.
        let said: Vec<String> = hosts
            .actions
            .iter()
            .filter(|(_, c)| c.first().is_some_and(|p| p == "systemctl"))
            .map(|(_, c)| c.join(" "))
            .collect();
        assert!(
            said.iter().all(
                |c| c.starts_with("systemctl enable --now industry-adapter@")
                    || c.starts_with("systemctl try-restart industry-adapter@")
                    || c == "systemctl try-restart industry-gateway.service"
            ),
            "systemd was asked to do something else: {said:?}"
        );
    }

    /// The one `daemon-reload` stands before any row's word: `init` reads
    /// the units once for the core and the hosts together.
    #[test]
    fn the_units_are_read_once_before_any_host_starts() {
        let (d, at, _s) = example("adapter-reload", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let a = provision::layout::Answers {
            settings_url: "git@github.com:acme/settings.git".to_owned(),
            settings_dir: None,
            names: None,
        };
        provision::layout::save(&l, &a).unwrap();
        let h = common::Host::default();
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        h.answer("systemctl is-enabled", 1, "");
        industry_host::init::units_only(&h, &l, None, &mut |_| {}).unwrap();
        assert_eq!(
            h.count("systemctl daemon-reload"),
            1,
            "systemd read the units twice"
        );
        let calls: Vec<String> = h.calls.borrow().clone();
        let reload_at = calls
            .iter()
            .position(|c| c == "systemctl daemon-reload")
            .unwrap();
        let enable_at = calls
            .iter()
            .position(|c| c.starts_with("systemctl enable --now industry-adapter@"))
            .unwrap();
        assert!(reload_at < enable_at, "{calls:#?}");
    }

    /// A row whose unit will not start is said, and the run stops with its
    /// failure: the other rows keep the word they were given.
    #[test]
    fn a_row_that_fails_is_said_and_the_others_still_stand() {
        let (d, at, s) = example("adapter-failure", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let h = common::Host::default();
        h.answer("systemctl is-enabled", 1, "");
        let mut hosts = industry_host::adapter::sync(
            &h,
            &l,
            &s,
            &settings::view::Named {
                settings: "acme/settings",
                backlog: None,
                components: &[],
                code_host: Some("https://github.com/"),
            },
            &common::carried_pin(),
            None,
            &mut |_| {},
        )
        .unwrap();
        assert!(!hosts.actions.is_empty(), "nothing was asked of systemd");
        let failing = hosts
            .actions
            .iter()
            .find(|(_, c)| {
                c.join(" ")
                    .starts_with("systemctl enable --now industry-adapter@")
            })
            .unwrap()
            .1
            .join(" ");
        h.answer(&failing, 1, "");
        let started = hosts.actions.len();
        industry_host::adapter::sync_start(&h, &mut hosts, &mut |_| {});
        assert_eq!(hosts.failures.len(), 1, "{:?}", hosts.failures);
        assert!(
            hosts.failures[0].contains("industry-adapter@"),
            "{:?}",
            hosts.failures
        );
        let calls: Vec<String> = h.calls.borrow().clone();
        let said = calls
            .iter()
            .filter(|c| c.starts_with("systemctl enable --now industry-adapter@"))
            .count();
        assert_eq!(said, started, "a failing row stopped the rows after it");
    }

    /// A unit names its row, its pinned program and its sockets, and the
    /// drop-in sorts after the one a container image writes for every
    /// service.
    #[test]
    fn a_unit_names_its_row_and_the_drop_in_sorts_after_the_images_drop() {
        let pins = vec!["a".repeat(64)];
        let parts = provision::layout::adapter_unit(&provision::layout::AdapterSpec {
            id: "e304cbd5",
            repo: "acme/repo",
            lib: "/usr/local/lib/industry",
            tag: "v2.2.0-alpha.2",
            login_uid: 999,
            listener: "adapter.industry.internal:8481",
            pins: &pins,
            listener_addresses: &["192.0.2.1".to_owned()],
            extra_env: &[],
            extra_paths: &[],
        });
        assert_eq!(parts.len(), 2, "a unit without its drop-in");
        let (name, text) = &parts[0];
        assert_eq!(name, "industry-adapter@e304cbd5.service");
        for want in [
            "User=tehas-ad-e304cbd5",
            "/usr/local/lib/industry/adapter/v2.2.0-alpha.2/tehas-adapter",
            "Environment=TEHAS_REPO=acme/repo",
            "Environment=TEHAS_ADAPTER_UPSTREAM=https://adapter.industry.internal:8481",
            &format!("Environment=\"TEHAS_ADAPTER_UPSTREAM_SPKI={}\"", pins[0]),
            "ReadWritePaths=/var/lib/tehas/e304cbd5/sock",
            "LoadCredential=upstream-cert:/etc/industry/adapter/e304cbd5/client.pem",
        ] {
            assert!(text.contains(want), "the unit does not say {want}:\n{text}");
        }
        assert!(
            !text.contains("@REPO@") && !text.contains("@ID@"),
            "a mark was left:\n{text}"
        );
        let (dropin, text) = &parts[1];
        assert_eq!(
            dropin,
            "industry-adapter@e304cbd5.service.d/zzzz-tehas.conf"
        );
        assert!(
            text.contains("LoadCredential=upstream-key:/etc/industry/adapter/e304cbd5/client.key")
        );
        assert!(
            "zzz-lxc-service.conf" < provision::layout::ADAPTER_DROPIN_NAME,
            "the image's drop-in sorts after ours, and it would undo ours"
        );
        // The credential host stands without a repository.
        let (name, text) = &provision::layout::adapter_unit(&provision::layout::AdapterSpec {
            id: "e265b6f5",
            repo: "",
            lib: "/usr/local/lib/industry",
            tag: "v2.2.0-alpha.2",
            login_uid: 999,
            listener: "adapter.industry.internal:8481",
            pins: &[],
            listener_addresses: &["192.0.2.1".to_owned()],
            extra_env: &[],
            extra_paths: &[],
        })[0];
        assert_eq!(name, "industry-adapter@e265b6f5.service");
        assert!(
            !text.contains("TEHAS_REPO"),
            "the credential host speaks for a repository"
        );
    }

    /// The check opens every row and says which do not answer; a factory
    /// of 2.2 or later on the gateway whose machine still holds the App's
    /// key fails it, naming the file.
    #[test]
    fn the_check_names_the_rows_that_do_not_answer_and_a_machine_that_keeps_the_key() {
        let (d, at, mut s) = example("adapter-check", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let h = common::Host::default();
        let mut hosts = industry_host::adapter::sync(
            &h,
            &l,
            &s,
            &settings::view::Named {
                settings: "acme/settings",
                backlog: None,
                components: &[],
                code_host: Some("https://github.com/"),
            },
            &common::carried_pin(),
            None,
            &mut |_| {},
        )
        .unwrap();
        industry_host::adapter::sync_start(&h, &mut hosts, &mut |_| {});
        let mut said = Vec::new();
        let _ = industry_host::check_run(&h, &l, &s, &mut |e| said.push(e.to_owned()));
        // No host answers under the test folder: each row is said by name.
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        for row in &doc.rows {
            assert!(
                said.iter()
                    .any(|e| e.contains(&row.repository) && e.contains("does not answer")),
                "{} is not said: {said:?}",
                row.repository
            );
        }
        assert!(
            said.iter().all(|e| !e.contains("the credential host")),
            "the check still says a word about the credential host: {said:?}"
        );
        // The App's key on the machine of a 2.2 factory on the gateway
        // fails the check, named.
        name_pair(&l, &mut s);
        let path = format!("{CONFIG}/github-app.pem");
        let _home = machine_with(&h, true, &["github-app.pem"]);
        let outcome =
            industry_host::check_run(&h, &l, &s, &mut |_| {}).expect_err("a kept key passed");
        assert!(
            outcome
                .iter()
                .any(|f| f.contains("acme-web") && f.contains(&path)),
            "the kept key is not named: {outcome:?}"
        );
        // Without the key the check says nothing about it.
    }

    /// The 2.2 line starts where tehas lost its built-in client: the ninth
    /// alpha. A pre-release sorts before its final, so the bar is that tag
    /// and the beta is on the line.
    #[test]
    fn the_2_2_line_holds_its_betas_and_candidates() {
        for (tag, crosses) in [
            ("v2.1.3", false),
            ("v2.2.0-alpha.1", false),
            ("v2.2.0-alpha.8", false),
            ("v2.2.0-alpha.9", true),
            ("v2.2.0-alpha.10", true),
            ("v2.2.0-beta.1", true),
            ("v2.2.0-rc.1", true),
            ("v2.2.0", true),
            ("v2.3.0-alpha.1", true),
            ("main", false),
        ] {
            assert_eq!(industry_host::adapter::crosses_2_2(tag), crosses, "{tag}");
        }
    }

    /// Where acme-web's machine keeps the factory's files.
    const CONFIG: &str = "/home/tehas/.config/tehas";

    /// What a key file of these laws holds.
    const MADE_UP: &str = "made-up-words-of-a-key";

    /// Files beside the key, on every machine of these laws.
    const OTHERS: [&str; 4] = [
        "instance/instance.env",
        "env",
        "instance-dir",
        "adapter-app.client-id",
    ];

    /// Each name a file of the App's key can have there, one of the copies
    /// whose names end in what a run drew among them.
    const KEY_NAMES: [&str; 11] = [
        "github-app.pem",
        "github-app.pem.setup",
        "github-app.pem.new",
        ".github-app.pem.new",
        ".github-app.pem.setup.new",
        "adapter-app.pem",
        "adapter-app.pem.setup",
        "adapter-app.pem.new",
        ".adapter-app.pem.new",
        ".adapter-app.pem.setup.new",
        ".tehas-key.0a1b2c",
    ];

    /// acme-web's machine, running, with the certificate an install on the
    /// gateway puts there where `client`, and `keys` among the factory's
    /// files. Those stand in the folder this gives, and the real `find` looks
    /// there.
    fn machine_with(h: &common::Host, client: bool, keys: &[&str]) -> testing::TestDir {
        let user = provision::UserName::new("tehas").unwrap();
        let acme = Target::Factory(MachineName::new("acme-web").unwrap());
        let ids = provision::Ids {
            uid: 1001,
            gid: 1001,
        };
        let port = h.port();
        port.machine(&acme, provision::Presence::Running);
        port.user(&acme, &user, ids);
        if client {
            let at = provision::create::client_cert_on_machine("tehas");
            port.file(&acme, &GuestPath::new(&at).unwrap(), b"a certificate");
        }
        let home = testing::TestDir::new("factory-files");
        for name in keys.iter().chain(&OTHERS) {
            std::fs::create_dir_all(home.join(name).parent().unwrap()).unwrap();
            std::fs::write(home.join(name), MADE_UP).unwrap();
        }
        let at = home.path().display().to_string();
        port.guest(move |_, run, _, _| {
            if run.cmd.program() != "find" {
                return None;
            }
            let args = run.cmd.args().iter().map(|a| a.replace(CONFIG, &at));
            let out = std::process::Command::new("find").args(args).output();
            let out = out.unwrap();
            Some(provision::Ran {
                ended: provision::Ended::Exit(out.status.code().unwrap()),
                stdout: out.stdout,
                said: String::from_utf8(out.stderr).unwrap(),
            })
        });
        home
    }

    /// acme-web's settings name its client pair: it asks for the gateway.
    fn name_pair(l: &Layout, s: &mut settings::Settings) {
        let pair = industry_host::adapter::upstream_dir(l, "acme-web");
        let f = s.factories.get_mut("acme-web").unwrap();
        f.adapter_client_cert = Some(pair.join("client.pem"));
        f.adapter_client_key = Some(pair.join("client.key"));
    }

    /// The lines, failed and said, that speak of the App's key on a machine:
    /// of `doctor`, or of the check that `init` and `upgrade` end with. No
    /// line shows a word of a key, and no file of the factory's is read.
    fn key_lines(
        h: &common::Host,
        l: &Layout,
        s: &settings::Settings,
        doctor: bool,
    ) -> (Vec<String>, Vec<String>) {
        let mut said = Vec::new();
        let mut say = |e: &str| said.push(e.to_owned());
        let ended = if doctor {
            industry_host::doctor(h, l, s, &mut say)
        } else {
            industry_host::check_run(h, l, s, &mut say)
        };
        let mut failed = ended.err().unwrap_or_default();
        assert!(
            failed.iter().chain(&said).all(|e| !e.contains(MADE_UP)),
            "a word of a key is shown: {failed:?} {said:?}"
        );
        let read = |c: &provision::Call| matches!(c, provision::Call::Read(_, p) if p.as_str().starts_with(CONFIG));
        assert!(!h.port().calls().iter().any(read), "a file is read");
        for lines in [&mut failed, &mut said] {
            lines.retain(|e| e.contains("key of the adapter's app"));
        }
        (failed, said)
    }

    /// A host whose adapter's hosts stand, with acme-web at `tag` and its
    /// settings naming the client pair where `pair`.
    fn host_at(tag: &str, pair: bool) -> (testing::TestDir, common::Host, settings::Settings) {
        let (d, _at, mut s) = example("adapter-factory-key", tag);
        let l = Layout::under(&d);
        let h = common::Host::default();
        rows_sync(&h, &l, &s);
        if pair {
            name_pair(&l, &mut s);
        }
        (d, h, s)
    }

    /// A plain create and a plain upgrade give a factory the App's key, so
    /// one off the gateway that holds it, under any name, fails no check, on
    /// the beta or the final: a failed check rolls `industry upgrade` back.
    /// One whose settings name a pair its machine was never given is off it
    /// still.
    #[test]
    fn a_factory_off_the_gateway_keeps_the_key_it_was_given() {
        for (tag, pair) in [
            ("v2.2.0-beta.1", false),
            ("v2.2.0", false),
            ("v2.2.0", true),
        ] {
            let (d, h, s) = host_at(tag, pair);
            let _home = machine_with(&h, false, &KEY_NAMES);
            for doctor in [true, false] {
                let lines = key_lines(&h, &Layout::under(&d), &s, doctor);
                assert_eq!(lines, (vec![], vec![]), "{tag}, pair {pair}");
            }
        }
    }

    /// A factory on the gateway needs no key, so one left on its machine
    /// fails the check from the first tag of the 2.2 line on, and the same
    /// machine without the key passes. A factory of 2.1 is not asked.
    #[test]
    fn a_factory_on_the_gateway_that_still_holds_the_key_fails_the_check() {
        for (tag, asked) in [
            ("v2.1.3", false),
            ("v2.2.0-alpha.9", true),
            ("v2.2.0-beta.1", true),
            ("v2.2.0", true),
        ] {
            let (d, h, s) = host_at(tag, true);
            let l = Layout::under(&d);
            let _none = machine_with(&h, true, &[]);
            assert_eq!(key_lines(&h, &l, &s, false), (vec![], vec![]), "{tag}");
            let _key = machine_with(&h, true, &["github-app.pem"]);
            let (failed, _) = key_lines(&h, &l, &s, false);
            assert_eq!(failed.len(), usize::from(asked), "{tag}: {failed:?}");
            // An upgrade to the tag the machine runs installs nothing: the
            // way out is a create.
            let path = format!("{CONFIG}/github-app.pem,");
            let named = |f: &String| f.contains(&path) && f.contains("factory create acme-web");
            assert!(failed.iter().all(named), "{tag}: {failed:?}");
        }
    }

    /// `doctor` fails for the key under each name it can have, names the path
    /// it found, and of several each. `init` and `upgrade` say what they did
    /// not make: they fail for the name industry gives a factory alone.
    #[test]
    fn doctor_names_each_key_file_and_an_upgrade_is_not_rolled_back_for_it() {
        let (d, h, s) = host_at("v2.2.0", true);
        let l = Layout::under(&d);
        let _none = machine_with(&h, true, &[]);
        assert_eq!(key_lines(&h, &l, &s, true), (vec![], vec![]));
        for name in KEY_NAMES {
            let _home = machine_with(&h, true, &[name]);
            let (failed, said) = key_lines(&h, &l, &s, true);
            let at = format!("adapter's app at {CONFIG}/{name}, which");
            assert!(failed.len() == 1 && said.is_empty(), "{name}: {failed:?}");
            assert!(failed[0].contains(&at), "{name}: {failed:?}");
            assert!(failed[0].contains("sudo industry factory create acme-web"));
            let (upgrade, said) = key_lines(&h, &l, &s, false);
            let ours = name == "github-app.pem";
            assert_eq!((upgrade.len(), said.len()), (ours.into(), (!ours).into()));
            assert_eq!([upgrade, said].concat(), failed, "{name}");
        }
        let _both = machine_with(&h, true, &["github-app.pem", "adapter-app.pem"]);
        let (failed, _) = key_lines(&h, &l, &s, true);
        for name in ["github-app.pem", "adapter-app.pem"] {
            assert!(
                failed[0].contains(&format!("{CONFIG}/{name}")),
                "{failed:?}"
            );
        }
    }

    /// The keys among the files a create kept are told with what is true of
    /// that folder: no create takes them away, and a person looks first. Where
    /// a putting back was cut, whichever part it had done, the folder may hold
    /// the only key, and the words say to keep it. `init` and `upgrade` say it.
    #[test]
    fn doctor_names_the_keys_among_the_kept_files_with_what_is_true_of_them() {
        let (d, h, s) = host_at("v2.2.0", true);
        let l = Layout::under(&d);
        const WHOLE: [&str; 5] = [
            "industry-kept/instance/instance.env",
            "industry-kept/env",
            "industry-kept/instance-dir",
            "industry-kept/github-app.pem",
            "industry-kept/adapter-app.pem",
        ];
        // How many of the kept files went back, and what is not in place.
        for (back, lacks, cut) in [
            (0, None, false),
            (0, Some("instance/instance.env"), true),
            (0, Some("env"), true),
            (0, Some("instance-dir"), true),
            (1, None, true),
            (2, None, true),
            (3, None, true),
            (4, None, true),
        ] {
            let case = format!("{back} back, without {lacks:?}");
            let home = machine_with(&h, true, &WHOLE[back..]);
            if let Some(file) = lacks {
                std::fs::remove_file(home.join(file)).unwrap();
            }
            let (failed, said) = key_lines(&h, &l, &s, true);
            assert!(failed.len() == 1 && said.is_empty(), "{case}: {failed:?}");
            let line = &failed[0];
            assert!(line.contains(&format!("{CONFIG}/industry-kept/adapter-app.pem")));
            let github = line.contains(&format!("{CONFIG}/industry-kept/github-app.pem"));
            assert_eq!(github, back < 4, "{case}: {line}");
            assert!(line.contains("The next create stops at that folder, and none takes"));
            assert!(!line.contains("which takes the key away"), "{case}: {line}");
            assert_eq!(
                line.contains("do not remove it as it is"),
                cut,
                "{case}: {line}"
            );
            assert_eq!(line.contains("Look first: "), !cut, "{case}: {line}");
            assert_eq!(key_lines(&h, &l, &s, false), (vec![], failed), "{case}");
        }
        // With a key in place too, the folder comes first.
        let _both = machine_with(&h, true, &[&WHOLE[..], &["adapter-app.pem"]].concat());
        let (failed, _) = key_lines(&h, &l, &s, true);
        assert_eq!(failed.len(), 2, "{failed:?}");
        let first = format!("(see to {CONFIG}/industry-kept first, then drain it");
        assert!(failed[1].contains(&first), "{failed:?}");
        // Kept files without a key are the create's to tell.
        let _no_key = machine_with(&h, true, &WHOLE[..3]);
        assert_eq!(key_lines(&h, &l, &s, true), (vec![], vec![]));
    }

    /// The factory's user picks the names and the number of the copies: no
    /// control sign of one is shown, no part of one passes for a name of its
    /// own, and a few are named with how many more there are.
    #[test]
    fn doctor_shows_a_few_copies_and_no_control_sign_of_their_names() {
        let (d, h, s) = host_at("v2.2.0", true);
        let l = Layout::under(&d);
        let odd = ".tehas-key.\u{1b}[2J\u{7}\u{9b}\r\nfgithub-app.pem";
        let _odd = machine_with(&h, true, &[odd]);
        let (_, said) = key_lines(&h, &l, &s, false);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(!said[0].contains(char::is_control), "{said:?}");
        assert!(!said[0].contains(&format!("{CONFIG}/github-app.pem")));
        for (there, more) in [
            (3, None),
            (4, Some("1 more at ")),
            (500, Some("497 more at ")),
        ] {
            let names: Vec<String> = (0..there).map(|n| format!(".tehas-key.{n}")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let _home = machine_with(&h, true, &names);
            let (failed, _) = key_lines(&h, &l, &s, true);
            let shown = failed[0].matches("/.tehas-key.").count();
            assert_eq!(shown, 3 + usize::from(more.is_some()), "{failed:?}");
            let said =
                more.is_none_or(|m| failed[0].contains(&format!("{m}{CONFIG}/.tehas-key.*")));
            assert!(said, "{failed:?}");
        }
    }

    /// The name of a copy is the factory's word, and stands in quotes.
    #[test]
    fn a_copy_s_name_names_no_step() {
        let (d, h, s) = host_at("v2.2.0", true);
        let l = Layout::under(&d);
        let name = ".tehas-key.x. Next: sudo sh other";
        let _odd = machine_with(&h, true, &[name]);
        let (failed, said) = key_lines(&h, &l, &s, true);
        let told: Vec<&String> = failed.iter().chain(&said).collect();
        let told: Vec<_> = told.iter().filter(|l| l.contains(name)).collect();
        assert!(!told.is_empty(), "{failed:?} {said:?}");
        for line in told {
            assert!(line.contains(&format!("/{name}\"")), "{line}");
        }
    }

    /// A link in the key's place is told by its own path, whatever it names,
    /// and a folder that cannot be listed is told as such: `doctor` fails for
    /// it, and `init` and `upgrade` say it.
    #[test]
    fn doctor_follows_no_link_and_says_a_folder_that_cannot_be_listed() {
        let (d, h, s) = host_at("v2.2.0", true);
        let l = Layout::under(&d);
        let home = machine_with(&h, true, &[]);
        for to in ["/nowhere/a-key", "/etc", "env"] {
            let link = home.join("adapter-app.pem");
            std::os::unix::fs::symlink(to, &link).unwrap();
            let (failed, _) = key_lines(&h, &l, &s, true);
            assert!(
                failed.len() == 1 && failed[0].contains("/adapter-app.pem, which"),
                "{to}: {failed:?}"
            );
            assert!(!failed[0].contains(to), "{to}: {failed:?}");
            std::fs::remove_file(link).unwrap();
        }
        // One in the place of the key industry gives is said by an upgrade.
        std::os::unix::fs::symlink("/nowhere/a-key", home.join("github-app.pem")).unwrap();
        let (failed, _) = key_lines(&h, &l, &s, true);
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert_eq!(key_lines(&h, &l, &s, false), (vec![], failed));
        let gone = machine_with(&h, true, &[]);
        std::fs::remove_dir_all(gone.path()).unwrap();
        let (failed, _) = key_lines(&h, &l, &s, true);
        assert!(
            failed.len() == 1 && failed[0].contains("cannot be read"),
            "{failed:?}"
        );
        let (upgrade, said) = key_lines(&h, &l, &s, false);
        assert_eq!((upgrade, said), (vec![], failed));
    }

    /// A factory whose settings name its pair before its create has no
    /// machine to ask, and a stopped machine cannot be read: neither fails
    /// the check `init` and `upgrade` end with.
    #[test]
    fn a_gateway_factory_whose_machine_does_not_run_fails_no_check() {
        let (d, _at, mut s) = example("adapter-gateway-stopped", "v2.2.0");
        let l = Layout::under(&d);
        let h = common::Host::default();
        rows_sync(&h, &l, &s);
        name_pair(&l, &mut s);
        let acme = Target::Factory(MachineName::new("acme-web").unwrap());
        h.port().machine(&acme, provision::Presence::Missing);
        let none = (Vec::new(), Vec::new());
        assert_eq!(key_lines(&h, &l, &s, false), none, "not made");
        h.port().machine(&acme, provision::Presence::Stopped);
        let (failed, said) = key_lines(&h, &l, &s, false);
        assert!(failed.is_empty(), "{failed:?}");
        assert!(
            said.iter().any(|e| e.contains("is not checked")),
            "a machine nobody read is not said: {said:?}"
        );
    }

    /// The pack builds the one uncompressed adapter tar from the factory's
    /// tarball and compares every member with the pin, and the package
    /// holds the same members in its adapter folder; the tar is no row of
    /// the release programs list.
    #[test]
    fn the_pack_carries_the_adapter_files_and_compares_each_member_with_the_pin() {
        let pack = repo_file("scripts/pack-release.sh");
        assert!(
            pack.contains("vendor/tehas-adapter.pin"),
            "the pack reads no pin"
        );
        assert!(
            pack.contains("is not the pinned factory tarball"),
            "the pack trusts a name"
        );
        assert!(
            pack.contains("the pin says"),
            "no member is compared with the pin"
        );
        assert!(
            pack.contains("-cf \"$stage/industry-adapter-files\""),
            "no uncompressed tar is built"
        );
        assert!(
            pack.contains("cp -R \"$tarroot\" \"$stage/adapter\""),
            "the package has no adapter folder of the pinned members"
        );
        assert!(
            !pack.contains("cp -R \"$unpack/$top/libexec\""),
            "the pack copies the factory's own programs beside the pinned members"
        );
        let programs = fixture("release-programs-2.0");
        assert!(
            !repo_file("crates/industry/src/release-programs").contains("industry-adapter-files"),
            "the adapter tar is a row of the release programs list"
        );
        let _ = programs;
        let install = repo_file("deploy/install");
        assert!(
            install.contains("industry-adapter-files"),
            "deploy/install does not carry the adapter tar to the host"
        );
        let flow = repo_file(".github/workflows/release.yml");
        // The fetch is told which pin it reads (tehas-app/tehas-industry#3106):
        // each call names its kind after OUT, with BASE last.
        assert!(
            flow.contains("scripts/fetch-factory-tarball.sh vendor/tehas-adapter.pin vendor/tehas/host/release/minisign.pub \"$RUNNER_TEMP\" adapter"),
            "the workflow does not fetch the factory's files through the script, told its kind"
        );
        assert!(
            flow.contains("scripts/fetch-factory-tarball.sh vendor/tehas-front.pin vendor/tehas/host/release/minisign.pub \"$RUNNER_TEMP/front\" front"),
            "the workflow does not fetch the front's tarball through the script, told its kind"
        );
        let fetch = repo_file("scripts/fetch-factory-tarball.sh");
        assert!(
            fetch.contains("Trusted comment: tehas"),
            "the fetch does not check what tehas signed"
        );
    }

    /// Sixty-four lower case hex digits of a pin, all one letter.
    fn fake_pin(c: char) -> String {
        (0..64).map(|_| c).collect()
    }

    /// The pin a row answers with when its run is given `pin`: each row
    /// has a key of its own, and the rows file takes no pin twice.
    fn row_pin(pin: &str, id: &str) -> String {
        format!("{}{id}", &pin[id.len()..])
    }

    /// The pin question of one certificate file, and its answer.
    fn pin_answer(h: &common::Host, file: &Path, pin: &str) {
        h.answer(
            &format!("sh -c openssl x509 -pubkey -noout -in {}", file.display()),
            0,
            &format!("SHA256(stdin)= {pin}"),
        );
    }

    /// The answers a rows run gives: no user stands, nothing is enabled,
    /// the listener's certificate answers with `listener` and every row's
    /// client certificate with its own [`row_pin`] of `row`.
    fn dial_answers(
        h: &common::Host,
        l: &Layout,
        s: &settings::Settings,
        listener: &str,
        row: &str,
    ) {
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        // systemd says the units stand: rows only move when their own
        // pins or files move, which is what these laws vary.
        h.answer("systemctl is-enabled", 0, "");
        pin_answer(
            h,
            &industry_host::adapter::etc(l).join("listener.pem"),
            listener,
        );
        for x in host_rows(s) {
            pin_answer(
                h,
                &industry_host::adapter::cert_dir(l, x.id.as_str()).join("client.pem"),
                &row_pin(row, x.id.as_str()),
            );
        }
    }

    /// The rows of the example at the host's place.
    fn host_rows(s: &settings::Settings) -> Vec<settings::view::Row> {
        settings::view::rows(s, settings::view::Place::Host, &named("acme/settings")).unwrap()
    }

    /// One sync of the example's rows, with nothing to say.
    fn rows_sync(
        h: &common::Host,
        l: &Layout,
        s: &settings::Settings,
    ) -> industry_host::adapter::Sync {
        industry_host::adapter::sync(
            h,
            l,
            s,
            &named("acme/settings"),
            &common::carried_pin(),
            None,
            &mut |_| {},
        )
        .unwrap()
    }

    /// The pins a row's unit dials by, as its unit file says them.
    fn unit_dial(l: &Layout, id: &str) -> String {
        let at = l
            .units()
            .join(industry_host::adapter::adapter_unit_name(id));
        let text = std::fs::read_to_string(&at).unwrap_or_else(|e| panic!("{}: {e}", at.display()));
        let mark = "Environment=\"TEHAS_ADAPTER_UPSTREAM_SPKI=";
        let at = text
            .find(mark)
            .unwrap_or_else(|| panic!("the unit of {id} dials by no pins:\n{text}"));
        text[at + mark.len()..]
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    }

    /// The example with its settings in place and every certificate file
    /// standing, so each pin is read rather than kept empty.
    fn dial_example(
        what: &str,
    ) -> (
        testing::TestDir,
        Layout,
        settings::Settings,
        Vec<settings::view::Row>,
    ) {
        let (d, at, s) = example(what, "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let rows = host_rows(&s);
        std::fs::create_dir_all(industry_host::adapter::etc(&l)).unwrap();
        std::fs::write(
            industry_host::adapter::etc(&l).join("listener.pem"),
            b"the listener's certificate",
        )
        .unwrap();
        for row in &rows {
            let dir = industry_host::adapter::cert_dir(&l, row.id.as_str());
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("client.pem"), b"the row's certificate").unwrap();
        }
        (d, l, s, rows)
    }

    /// Every row's unit dials by the listener pins of its own rows file:
    /// the units and the file must never name the gateway apart, or the
    /// rows dial at a listener their own file does not vouch for.
    #[test]
    fn each_row_unit_dials_by_the_listener_pins_of_its_own_file() {
        let (_d, l, s, _rows) = dial_example("adapter-unit-pins");
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.listener.spki, [fake_pin('a')], "{:?}", doc.listener);
        for row in &doc.rows {
            assert_eq!(
                unit_dial(&l, &row.id),
                doc.listener.spki.join(" "),
                "the unit of {} does not dial by its own file's listener pins",
                row.repository
            );
        }
    }

    /// A renewal of the listener's certificate: the new pin first and the
    /// old kept beside it for exactly one run, in the rows file and in
    /// every unit alike; on the run after it the old pin falls out of both.
    #[test]
    fn a_renewed_listener_moves_the_rows_file_and_the_units_together() {
        let (_d, l, s, _rows) = dial_example("adapter-unit-renewal");
        let h = common::Host::default();
        // The first run: one pin.
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.listener.spki, [fake_pin('a')]);
        for row in &doc.rows {
            assert_eq!(unit_dial(&l, &row.id), doc.listener.spki.join(" "));
        }
        // The renewal: the new pin first, the old kept beside it, once.
        dial_answers(&h, &l, &s, &fake_pin('b'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.listener.spki, [fake_pin('b'), fake_pin('a')]);
        for row in &doc.rows {
            assert_eq!(unit_dial(&l, &row.id), doc.listener.spki.join(" "));
            assert_eq!(
                row.spki,
                [row_pin(&fake_pin('e'), &row.id)],
                "the row's own pin moved"
            );
        }
        // The run after: the old pin has served its one run and is gone.
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.listener.spki, [fake_pin('b')]);
        for row in &doc.rows {
            assert_eq!(unit_dial(&l, &row.id), doc.listener.spki.join(" "));
        }
    }

    /// A row entry keeps its client pin: the rows' own pins stand in the
    /// file's entries, and the units' listener pins never move into them.
    #[test]
    fn a_row_entry_keeps_its_client_pin() {
        let (_d, l, s, _rows) = dial_example("adapter-unit-rowpin");
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        for row in &doc.rows {
            assert_eq!(
                row.spki,
                [row_pin(&fake_pin('e'), &row.id)],
                "the entry of {}",
                row.repository
            );
            assert!(
                !row.spki.contains(&doc.listener.spki[0]),
                "a listener pin moved into the entry of {}",
                row.repository
            );
        }
    }

    /// Sync stands units for the rows alone: no unit, no drop-in, no user
    /// and no record of the credential host, and no word of it in any
    /// command. The credential host has left the host.
    #[test]
    fn sync_stands_units_for_the_rows_alone() {
        let (_d, l, s, _rows) = dial_example("adapter-cred-gone");
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let cred = settings::view::credential_row();
        let unit = industry_host::adapter::adapter_unit_name(cred.as_str());
        assert!(
            !l.units().join(&unit).exists(),
            "a credential unit was stood"
        );
        assert!(
            !l.units().join(format!("{unit}.d")).is_dir(),
            "a credential drop-in was stood"
        );
        assert!(
            !industry_host::adapter::instance_record(&l, cred.as_str()).exists(),
            "a credential record was stood"
        );
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(
            h.count("useradd --system"),
            doc.rows.len(),
            "a user beyond the rows was made"
        );
        assert!(
            h.calls.borrow().iter().all(|c| !c.contains(cred.as_str())),
            "a command spoke of the credential host: {:?}",
            h.calls.borrow()
        );
    }

    /// A machine that still carries the credential unit loses it: the sync
    /// takes it beside the rows that are gone, its file and its drop-in,
    /// stopped and disabled. Its user may stay.
    #[test]
    fn a_standing_credential_unit_is_stopped_disabled_and_taken_away() {
        let (_d, l, s, _rows) = dial_example("adapter-cred-down");
        let cred = settings::view::credential_row();
        let unit = industry_host::adapter::adapter_unit_name(cred.as_str());
        std::fs::create_dir_all(l.units()).unwrap();
        std::fs::write(l.units().join(&unit), "[Unit]\n").unwrap();
        std::fs::create_dir_all(l.units().join(format!("{unit}.d"))).unwrap();
        std::fs::write(
            l.units().join(format!("{unit}.d/zzzz-tehas.conf")),
            "[Service]\n",
        )
        .unwrap();
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let out = rows_sync(&h, &l, &s);
        let said: Vec<String> = out.actions.iter().map(|(_, c)| c.join(" ")).collect();
        assert!(
            said.iter()
                .any(|c| *c == format!("systemctl disable --now {unit}")),
            "the standing credential unit was not stopped and disabled: {said:?}"
        );
        let cleaned: Vec<String> = out
            .cleanup
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        assert!(
            cleaned.iter().any(|p| p.ends_with(&unit)),
            "the credential unit file stands: {cleaned:?}"
        );
        assert!(
            cleaned.iter().any(|p| p.ends_with(&format!("{unit}.d"))),
            "the credential drop-in folder stands: {cleaned:?}"
        );
        assert!(
            !h.calls.borrow().iter().any(|c| c.starts_with("userdel")),
            "the user was taken away, which may stay"
        );
    }

    /// The operator's own listener certificate is only ever asked: a
    /// nameless one is refused with one line naming the file and what it
    /// lacks, its bytes are never touched, and the rest of the sync goes
    /// on as it did.
    #[test]
    fn the_operators_nameless_certificate_is_refused_untouched() {
        let (d, at, mut s) = example("adapter-operator-cert", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let cert = d.path().join("operator.pem");
        // The sync only ever asks this file: its bytes need not be a
        // certificate, and stand as proof that they are never touched.
        let bytes = b"the operator's own bytes, nameless as far as the sync asks".to_vec();
        std::fs::write(&cert, &bytes).unwrap();
        let g = s.gateway.as_mut().unwrap();
        g.adapter_listen = Some("192.0.2.1:8481".parse().unwrap());
        g.adapter_cert = Some(cert.clone());
        g.adapter_cert_key = Some(d.path().join("operator.key"));
        let h = common::Host::default();
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        h.answer("systemctl is-enabled", 1, "");
        h.answer("sh -c openssl x509 -in", 1, "");
        let out = rows_sync(&h, &l, &s);
        let said: Vec<&String> = out
            .failures
            .iter()
            .filter(|f| f.contains(&cert.display().to_string()))
            .collect();
        assert_eq!(
            said.len(),
            1,
            "the nameless file is not refused by one line: {:?}",
            out.failures
        );
        assert!(
            said[0].contains("subject alternative name"),
            "the refusal does not say what the file lacks: {}",
            said[0]
        );
        assert_eq!(
            std::fs::read(&cert).unwrap(),
            bytes,
            "the operator's file was touched"
        );
        assert!(
            industry_host::adapter::rows_file(&l).is_file(),
            "the sync stopped at the refusal"
        );
    }

    /// The order of a renewal, to the step that bites: the certificate made
    /// again, the rows file written, then the gateway made to serve the new
    /// certificate, and only then the rows. A renewal from the same key
    /// keeps the pin, so the rows file may stand equal byte for byte and
    /// no row rule ever moves the listener, which would answer with the
    /// old bytes until it reloads: its turn still stands in the plan.
    #[test]
    fn the_gateway_is_made_to_serve_the_renewed_listener_certificate() {
        let (_d, l, s, rows) = dial_example("adapter-gateway-order");
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        // A run that makes the certificate again with the same pin: the
        // rows file stands equal byte for byte, and no row moves. Only the
        // gateway's turn can carry the new bytes to the listener.
        let before = std::fs::read(industry_host::adapter::rows_file(&l)).unwrap();
        let out = rows_sync(&h, &l, &s);
        assert_eq!(
            std::fs::read(industry_host::adapter::rows_file(&l)).unwrap(),
            before,
            "the rows file moved on a run that changed no pin"
        );
        let said: Vec<String> = out.actions.iter().map(|(_, c)| c.join(" ")).collect();
        assert!(
            said.contains(&"systemctl try-restart industry-gateway.service".to_owned()),
            "the listener answers with the old bytes: {said:?}"
        );
        assert!(
            said.iter().all(|c| !c.contains("industry-adapter@")),
            "a row moved although nothing of its own changed: {said:?}"
        );
        // A run where a row moves too: the gateway's turn stands before
        // the rows' own words.
        dial_answers(&h, &l, &s, &fake_pin('b'), &fake_pin('e'));
        let first = industry_host::adapter::cert_dir(&l, rows[0].id.as_str()).join("client.pem");
        pin_answer(&h, &first, &fake_pin('f'));
        let out = rows_sync(&h, &l, &s);
        let said: Vec<String> = out.actions.iter().map(|(_, c)| c.join(" ")).collect();
        let at_gateway = said
            .iter()
            .position(|c| c == "systemctl try-restart industry-gateway.service")
            .unwrap_or_else(|| panic!("the listener was never made to serve: {said:?}"));
        let at_row = said
            .iter()
            .position(|c| {
                c.starts_with("systemctl try-restart industry-adapter@")
                    || c.starts_with("systemctl enable --now industry-adapter@")
            })
            .unwrap_or_else(|| panic!("no row was moved: {said:?}"));
        assert!(
            at_gateway < at_row,
            "the rows were told before the listener served: {said:?}"
        );
    }

    // The workshop's rows in the machine's file: `workshop create` writes
    // them, and the sync of every five minutes keeps those that stand.

    const WORKSHOP: Target = Target::Service(Service::Workshop);

    /// The example with a workshop that shows acme-web, and the machine's
    /// rows standing from a first sync.
    fn workshop_example(
        what: &str,
    ) -> (testing::TestDir, Layout, settings::Settings, common::Host) {
        let (d, l, _, _) = dial_example(what);
        let toml = l.settings().join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap().replace(
            "\nservers = []\n",
            "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
        );
        std::fs::write(
            l.settings().join("factories/acme-web/millwright.env"),
            "MW_FACTORY=acme-web\n",
        )
        .unwrap();
        std::fs::write(
            &toml,
            format!(
                "{text}\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
                 model = \"qwen3.8-flash-next\"\npool = \"main\"\n\
                 url = \"http://industry.lan\"\n"
            ),
        )
        .unwrap();
        let s = settings::load(&l.settings()).unwrap_or_else(|e| panic!("{e}"));
        let h = common::Host::default();
        h.port().machine(&WORKSHOP, provision::Presence::Running);
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        (d, l, s, h)
    }

    /// A row of the workshop for `repository`, with the pin `pin`.
    fn workshop_row(repository: &str, pin: &str) -> RowEntry {
        RowEntry {
            id: settings::view::row_id(Place::Workshop, repository)
                .as_str()
                .to_owned(),
            place: "workshop".to_owned(),
            repository: repository.to_owned(),
            spki: vec![pin.to_owned()],
        }
    }

    /// The write `workshop create` makes: its rows in place of the old.
    fn create_writes(l: &Layout, s: &settings::Settings, rows: &[RowEntry]) {
        provision::change_rows(l, s, |standing| {
            let mut d = standing.expect("the machine's rows stand");
            d.rows.retain(|row| row.place == "host");
            d.rows.extend_from_slice(rows);
            Ok(d)
        })
        .unwrap();
    }

    /// The workshop's rows of the file as it stands.
    fn workshop_rows(l: &Layout) -> Vec<RowEntry> {
        let mut rows = read_rows(l).unwrap().unwrap().rows;
        rows.retain(|row| row.place == "workshop");
        rows
    }

    const WEB: &str = "example-org/acme-web";

    #[test]
    fn the_settings_pull_keeps_the_workshops_rows() {
        let (_d, l, mut s, h) = workshop_example("adapter-workshop-kept");
        let web = workshop_row(WEB, &fake_pin('d'));
        let both = [web.clone(), workshop_row("acme/settings", &fake_pin('2'))];
        create_writes(&l, &s, &both);
        let stood = read_rows(&l).unwrap().unwrap();
        let _ = rows_sync(&h, &l, &s);
        assert_eq!(read_rows(&l).unwrap().unwrap(), stood);
        // Rows the settings do not name: out.
        create_writes(
            &l,
            &s,
            &[
                workshop_row("acme/other", &fake_pin('1')),
                both[0].clone(),
                both[1].clone(),
            ],
        );
        let out = rows_sync(&h, &l, &s);
        assert_eq!(workshop_rows(&l), both);
        assert!(out.changed);
        // The repository of a kept row is the settings', never the file's.
        let mut bent = web.clone();
        bent.repository = "acme/other".to_owned();
        create_writes(&l, &s, &[bent]);
        let _ = rows_sync(&h, &l, &s);
        assert_eq!(workshop_rows(&l), std::slice::from_ref(&web));
        // No `[workshop]` any more, so no row of it.
        s.workshop = None;
        let _ = rows_sync(&h, &l, &s);
        assert_eq!(workshop_rows(&l), []);
    }

    /// A pull that takes a factory out of `[workshop] factories` takes its
    /// row's pin from the gateway's file, and the factory's own row of the
    /// host stands.
    #[test]
    fn the_settings_pull_takes_out_the_row_of_a_factory_no_longer_shown() {
        let (_d, l, mut s, h) = workshop_example("adapter-workshop-shown");
        let settings = workshop_row("acme/settings", &fake_pin('2'));
        let both = [workshop_row(WEB, &fake_pin('d')), settings.clone()];
        create_writes(&l, &s, &both);
        s.workshop.as_mut().unwrap().factories.clear();
        let _ = rows_sync(&h, &l, &s);
        assert_eq!(workshop_rows(&l), [settings]);
        let rows = read_rows(&l).unwrap().unwrap().rows;
        let of_the_host = |r: &RowEntry| r.place == "host" && r.repository == WEB;
        assert!(rows.iter().any(of_the_host), "{rows:#?}");
    }

    /// A pull that brings the settings without a backlog takes its row's pin
    /// from the gateway at once, and keeps the row while a setting names it.
    #[test]
    fn the_settings_pull_takes_out_a_row_that_no_setting_names_any_more() {
        let (_d, l, s, h) = workshop_example("adapter-workshop-backlog");
        let env = l.settings().join("factories/acme-web/millwright.env");
        std::fs::write(&env, "MW_FACTORY=acme-web\nMW_BACKLOG=acme/backlog\n").unwrap();
        let both = [
            workshop_row(WEB, &fake_pin('d')),
            workshop_row("acme/backlog", &fake_pin('2')),
        ];
        create_writes(&l, &s, &both);
        let _ = rows_sync(&h, &l, &s);
        assert_eq!(workshop_rows(&l), both);
        std::fs::write(&env, "MW_FACTORY=acme-web\n").unwrap();
        let _ = rows_sync(&h, &l, &s);
        assert_eq!(workshop_rows(&l), both[..1]);
    }

    /// A pin that becomes the host's after the workshop's row was written:
    /// the host's entry is written, and the row that clashes goes. The
    /// container cannot keep the machine's rows from standing.
    #[test]
    fn a_row_of_the_workshop_never_holds_the_hosts_own_up() {
        let (_d, l, mut s, h) = workshop_example("adapter-workshop-clash");
        create_writes(&l, &s, &[workshop_row(WEB, &fake_pin('d'))]);
        s.factories.get_mut("acme-web").unwrap().adapter_spki = vec![[0xdd; 32]];
        let mut said = Vec::new();
        industry_host::adapter::sync(
            &h,
            &l,
            &s,
            &named("acme/settings"),
            &common::carried_pin(),
            None,
            &mut |line| said.push(line.to_owned()),
        )
        .unwrap();
        assert_eq!(workshop_rows(&l), []);
        assert_eq!(read_rows(&l).unwrap().unwrap().rows.len(), 2);
        assert!(
            said.iter()
                .any(|e| e.contains(WEB) && e.contains("taken out")),
            "{said:?}"
        );
    }

    #[test]
    fn a_container_that_is_gone_takes_its_pins_with_it() {
        let (_d, l, s, h) = workshop_example("adapter-workshop-gone");
        let web = workshop_row(WEB, &fake_pin('d'));
        create_writes(&l, &s, std::slice::from_ref(&web));
        // No answer is no word that it is gone.
        let lost = provision::times_out(provision::Op::State);
        h.port().exists_as(&WORKSHOP, Err(lost));
        let _ = rows_sync(&h, &l, &s);
        assert_eq!(workshop_rows(&l), std::slice::from_ref(&web));
        h.port().exists_as(&WORKSHOP, Ok(false));
        let _ = rows_sync(&h, &l, &s);
        assert_eq!(workshop_rows(&l), []);
    }

    /// The host, with one write by another run in the middle of the sync:
    /// after it read the file and before it writes it.
    struct Between<'a, F: Fn()> {
        host: &'a common::Host,
        write: F,
        done: std::cell::Cell<bool>,
    }

    impl<F: Fn()> provision::create::Runner for Between<'_, F> {
        fn machine_host(&self) -> impl provision::MachineHost + '_ {
            self.host.machine_host()
        }

        fn machines(&self) -> impl provision::Machines + '_ {
            self.host.machines()
        }

        fn ask(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
            if program == "install" && !self.done.replace(true) {
                (self.write)();
            }
            self.host.ask(program, args)
        }

        fn run(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
            self.host.run(program, args)
        }
    }

    /// A sync that read the file before a create wrote and writes after it:
    /// the create's rows stand, also where the container was not there when
    /// the sync asked.
    #[test]
    fn a_sync_loses_no_row_a_create_wrote_meanwhile() {
        let (_d, l, s, h) = workshop_example("adapter-workshop-race");
        let synced = |fresh: &RowEntry| {
            let between = Between {
                host: &h,
                write: || create_writes(&l, &s, std::slice::from_ref(fresh)),
                done: std::cell::Cell::new(false),
            };
            industry_host::adapter::sync(
                &between,
                &l,
                &s,
                &named("acme/settings"),
                &common::carried_pin(),
                None,
                &mut |_| {},
            )
            .unwrap();
            assert!(between.done.get(), "the create never wrote");
            assert_eq!(workshop_rows(&l), std::slice::from_ref(fresh));
        };
        synced(&workshop_row(WEB, &fake_pin('d')));
        h.port().exists_as(&WORKSHOP, Ok(false));
        synced(&workshop_row(WEB, &fake_pin('1')));
    }

    /// The check says when the settings give the workshop no project while
    /// the gateway's file has a row of it, with the reason and the way out,
    /// and so it does of git's lock left in the checkout of the settings.
    #[test]
    fn the_check_says_when_the_gateway_takes_no_project_for_the_workshop() {
        let (_d, l, mut s, h) = workshop_example("adapter-workshop-held");
        let answers = provision::layout::Answers {
            settings_url: "git@github.com:acme/settings.git".to_owned(),
            settings_dir: None,
            names: None,
        };
        provision::layout::save(&l, &answers).unwrap();
        let about = |s: &settings::Settings| -> Vec<String> {
            let mut said = Vec::new();
            let _ = industry_host::check_run(&h, &l, s, &mut |e| said.push(e.to_owned()));
            said.retain(|e| e.contains("nothing else") || e.contains("takes no change"));
            said
        };
        let shown = s.workshop.clone();
        s.workshop = None;
        assert_eq!(about(&s), Vec::<String>::new(), "no row of the workshop");
        s.workshop = shown;
        create_writes(&l, &s, &[workshop_row(WEB, &fake_pin('d'))]);
        assert_eq!(about(&s), Vec::<String>::new(), "a factory is shown");
        let git = l.settings().join(".git");
        std::fs::create_dir_all(&git).unwrap();
        let lock = std::fs::File::create(git.join("index.lock")).unwrap();
        assert_eq!(about(&s), Vec::<String>::new(), "a pull under way");
        lock.set_modified(std::time::UNIX_EPOCH).unwrap();
        let said = about(&s);
        assert!(
            matches!(&said[..], [e] if e.contains(".git/index.lock is more than a minute old")),
            "{said:#?}"
        );
        std::fs::remove_file(git.join("index.lock")).unwrap();
        s.workshop = None;
        let said = about(&s);
        let held = "the settings have no [workshop], so the gateway serves the workshop the files \
                    of the settings repository and nothing else. If you took [workshop] out on \
                    purpose, there is nothing to do. If not, put it back there and pull it (sudo \
                    systemctl start industry-pull.service)";
        assert!(matches!(&said[..], [e] if e.starts_with(held)), "{said:#?}");
        let unread = industry_host::workshop_held(&l, "the settings do not load");
        let held = "nothing else: the settings do not load. Put it right there and pull it";
        assert!(unread.is_some_and(|e| e.contains(held)));
    }

    #[test]
    fn the_check_knocks_at_the_hosts_rows_alone() {
        let (_d, l, s, h) = workshop_example("adapter-workshop-check");
        let answers = provision::layout::Answers {
            settings_url: "git@github.com:acme/settings.git".to_owned(),
            settings_dir: None,
            names: None,
        };
        provision::layout::save(&l, &answers).unwrap();
        let said = || {
            let mut said = Vec::new();
            let _ = industry_host::check_run(&h, &l, &s, &mut |e| said.push(e.to_owned()));
            said
        };
        let unknown = format!(
            "the gateway does not know the workshop's certificate for {WEB}: \
             sudo industry workshop create"
        );
        let words = |said: &[String]| -> Vec<String> {
            let about = said.iter().filter(|e| e.contains("workshop's certificate"));
            about.cloned().collect()
        };
        // No row, and a row with no pin: said once each, and of the settings
        // repository's too.
        let of_settings = unknown.replace(WEB, "acme/settings");
        assert_eq!(words(&said()), [unknown.as_str(), of_settings.as_str()]);
        let own = workshop_row("acme/settings", &fake_pin('2'));
        let mut web = workshop_row(WEB, &fake_pin('d'));
        web.spki.clear();
        create_writes(&l, &s, &[web.clone(), own.clone()]);
        assert_eq!(words(&said()), [unknown.as_str()]);
        // Its pin is there: no word of it, nor of its socket.
        web.spki.push(fake_pin('d'));
        create_writes(&l, &s, &[web.clone(), own.clone()]);
        let told = said();
        assert_eq!(words(&told), Vec::<String>::new());
        let knocked = told.iter().filter(|e| e.contains("does not answer"));
        assert_eq!(knocked.count(), 2, "{told:?}");
        for row in [&web, &own] {
            assert!(told.iter().all(|e| !e.contains(&row.id)), "{told:?}");
        }
        // No container, nothing to know.
        create_writes(&l, &s, &[]);
        h.port().exists_as(&WORKSHOP, Ok(false));
        assert_eq!(words(&said()), Vec::<String>::new());
    }
}

/// The new package carries its members under the one top folder, and the
/// bootstrap reads them from there: the programs out of the top's `bin`
/// into `/usr/local/bin`, the skills out of the top's `skills` into the
/// share folder, and the adapter's files out of the top's `adapter` into
/// the installer folder of the tag: made new, and written by root's own
/// hand alone. Nothing is read from a flat top.
#[test]
fn bootstrap_reads_a_new_release_from_under_its_one_top_folder() {
    let steps = install_steps(
        "root@factory-host",
        "v9.0.0",
        "x86_64",
        Path::new("/tmp/d"),
        &industry_host::host_programs().unwrap(),
        None,
    );
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect();
    assert_eq!(
        lines,
        [
            "scp -q /tmp/d/tehas-industry-v9.0.0-linux-x86_64.tar.gz root@factory-host:/tmp/industry-v9.0.0.tar.gz",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v9.0.0.tar.gz -C /usr/local/bin \
             --strip-components=2 tehas-industry-v9.0.0/bin/industry \
             tehas-industry-v9.0.0/bin/industry-gateway \
             tehas-industry-v9.0.0/bin/industry-workshop tehas-industry-v9.0.0/bin/industry-mcp \
             tehas-industry-v9.0.0/bin/industry-millwright \
             tehas-industry-v9.0.0/bin/industry-interface",
            "ssh root@factory-host sudo install -d -m 0755 /usr/local/share/industry",
            "ssh root@factory-host sudo rm -rf /usr/local/share/industry/skills",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v9.0.0.tar.gz -C /usr/local/share/industry \
             --strip-components=1 tehas-industry-v9.0.0/skills",
            "ssh root@factory-host sudo rm -rf /usr/local/lib/industry/adapter/v9.0.0",
            "ssh root@factory-host sudo install -d -m 0755 /usr/local/lib/industry/adapter/v9.0.0",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v9.0.0.tar.gz \
             -C /usr/local/lib/industry/adapter/v9.0.0 --strip-components=2 \
             tehas-industry-v9.0.0/adapter",
            "ssh root@factory-host rm -f /tmp/industry-v9.0.0.tar.gz",
        ]
    );
}

/// A machine of another kind carries no adapter files: on an arm host the
/// release's adapter folder is read into nothing, and no step names the
/// adapter's folders at all.
#[test]
fn bootstrap_gives_an_arm_host_no_adapter_files() {
    let steps = install_steps(
        "root@factory-host",
        "v9.0.0",
        "aarch64",
        Path::new("/tmp/d"),
        &industry_host::host_programs().unwrap(),
        None,
    );
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect();
    assert!(
        lines.iter().all(|l| !l.contains("adapter")),
        "the arm host was given adapter files: {lines:#?}"
    );
    // The programs still come from under the top folder.
    assert!(
        lines
            .iter()
            .any(|l| l.contains("--strip-components=2 tehas-industry-v9.0.0/bin/industry ")),
        "{lines:#?}"
    );
}

fn law_path(at: &Path, p: &str) -> PathBuf {
    at.join(p.strip_prefix('/').unwrap_or(p))
}

/// Run the very lines of `steps` on this machine: the scp copy lands under
/// `at` by a plain copy, ssh lines run with host and `sudo` words dropped.
fn run_lines(at: &Path, steps: &[provision::create::Step]) {
    for s in steps {
        let l = line(s);
        let mut w: Vec<String> = match l.program {
            "scp" => {
                let to = law_path(at, l.args[2].split_once(':').unwrap().1);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::copy(&l.args[1], &to).unwrap();
                continue;
            }
            "ssh" => l.args[1..].to_vec(),
            other => panic!("{}: the bootstrap speaks no {other}", s.what),
        };
        w.retain(|x| x != "sudo");
        for x in &mut w {
            if let Some(p) = x.strip_prefix('/') {
                *x = law_path(at, p).display().to_string();
            }
        }
        let mut c = std::process::Command::new(&w[0]);
        let out = c.args(&w[1..]).output().unwrap();
        assert!(out.status.success(), "{}: {} failed", s.what, w.join(" "));
    }
}

/// The law's own pin: a `tag` line and a `file <hex> libexec/<name>` line each.
fn law_pin(body: &[u8]) -> adapter::Pin {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(body);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let carried = adapter::parse_pin(adapter::ADAPTER_PIN).unwrap();
    let mut text = "tag v9.9.9\n".to_owned();
    for n in carried.files.keys() {
        text.push_str(&format!("file {hex} libexec/{n}\n"));
    }
    adapter::parse_pin(&text).unwrap()
}

/// A truly packed release tarball of `tag`'s shape: `pinned_members` of the
/// rig, the packer over the very `adapter_tar`, plus the folders the lines name.
fn packed(tag: &str, arch: &str) -> Vec<u8> {
    if arch != "x86_64" {
        return release_package(tag);
    }
    let mut made = pinned_members(tag);
    let dirs = if provision::layout::release_is_new(tag) {
        let top = provision::layout::top_folder(tag);
        vec![format!("{top}/skills/"), format!("{top}/adapter/")]
    } else {
        vec!["skills/".to_owned()]
    };
    made.extend(dirs.into_iter().map(|d| (d, Vec::new(), 0o755)));
    let ms: Vec<(&str, &[u8], u32)> = made
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    crate::common::release_tar(&ms)
}

/// Pack `tag` for `arch`, run its lines whole under a law folder, and hand
/// back that folder with BIN, SHARE and the installer folder of the tag.
fn law_run(what: &str, tag: &str, arch: &str) -> (testing::TestDir, PathBuf, PathBuf, PathBuf) {
    law_run_of(what, tag, arch, &packed(tag, arch))
}

/// [`law_run`] over `package`, by a program newer than `tag`.
fn law_run_of(
    what: &str,
    tag: &str,
    arch: &str,
    package: &[u8],
) -> (testing::TestDir, PathBuf, PathBuf, PathBuf) {
    let r = testing::TestDir::new(what);
    let dl = r.path().join("dl");
    std::fs::create_dir_all(&dl).unwrap();
    let tar = dl.join(provision::layout::tarball(tag, arch));
    std::fs::write(&tar, package).unwrap();
    let host = provision::layout::Layout::system();
    let p = |x: &Path| law_path(r.path(), &x.display().to_string());
    let (bin, share, adapter) = (
        p(&host.bin()),
        p(host.skills().parent().unwrap()),
        p(&adapter::program_dir(&host, tag)),
    );
    std::fs::create_dir_all(&bin).unwrap();
    let programs = industry_host::bootstrap_programs(tag, arch, &dl, "v9.9.9").unwrap();
    let steps = install_steps("root@factory-host", tag, arch, &dl, &programs, None);
    run_lines(r.path(), &steps);
    (r, bin, share, adapter)
}

/// Host programs stand at BIN by their own names and nothing else, the skill
/// once at SHARE/skills, not doubled into `skills/skills`.
fn stands_at(d: &Path, share: &Path, extra: &[&str]) {
    let host = industry_host::host_programs().unwrap();
    let mut want: Vec<String> = host.iter().map(|p| p.to_string()).collect();
    want.extend(extra.iter().map(|x| x.to_string()));
    want.sort();
    let mut got = Vec::new();
    for e in std::fs::read_dir(d).unwrap() {
        got.push(e.unwrap().file_name().to_str().unwrap().to_owned());
    }
    got.sort();
    assert_eq!(got, want, "what stands under BIN");
    let sk = share.join("skills/millwright/SKILL.md");
    assert!(sk.is_file(), "no skill at SHARE/skills");
    let dd = share.join("skills/skills");
    assert!(!dd.exists(), "the skills stand doubled");
}

/// `tag`'s package for another kind of machine, without `program`.
fn packed_without(tag: &str, program: &str) -> Vec<u8> {
    let mut made = release_members(tag);
    let whole = made.len();
    made.retain(|(name, _, _)| name.rsplit('/').next() != Some(program));
    assert_eq!(made.len(), whole - 1, "{program} was not in the package");
    let members: Vec<(&str, &[u8], u32)> = made
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    crate::common::release_tar(&members)
}

/// An older release has no program that came later: the host gets every other,
/// in both shapes, and the lines run whole.
#[test]
fn bootstrap_takes_an_older_release_without_a_later_program() {
    let later = "industry-millwright";
    for tag in ["v2.1.0", "v9.0.0"] {
        let package = packed_without(tag, later);
        let (_r, bin, _, _) = law_run_of("bootstrap-older", tag, "aarch64", &package);
        for p in industry_host::host_programs().unwrap() {
            assert_eq!(bin.join(p).is_file(), p != later, "{tag}: {p}");
        }
    }
}

/// Of this program's own version, and of a newer one, every program is named,
/// so one that is missing stops the unpacking; and no release is without
/// `industry`.
#[test]
fn bootstrap_lets_no_program_of_a_whole_release_be_missing() {
    let r = testing::TestDir::new("bootstrap-whole");
    let (tag, arch) = ("v9.0.0", "aarch64");
    let tar = r.path().join(provision::layout::tarball(tag, arch));
    std::fs::write(&tar, packed_without(tag, "industry-millwright")).unwrap();
    let of = |own| industry_host::bootstrap_programs(tag, arch, r.path(), own);
    let whole = industry_host::host_programs().unwrap();
    assert_eq!(of("v9.0.0").unwrap(), whole);
    assert_eq!(of("v8.0.0").unwrap(), whole);
    assert_eq!(of("v9.0.1").unwrap().len(), whole.len() - 1);

    std::fs::write(&tar, packed_without(tag, "industry")).unwrap();
    let e = of("v9.0.1").unwrap_err();
    assert!(e.ends_with("holds no industry"), "{e}");
}

/// The first law of the packed tree, on the disk: the new-shape lines run
/// whole stand every program at BIN by its own name and none under a `bin`
/// under it, the skill once at SHARE/skills, and the adapter's members inside
/// the installer folder `program_dir` names: 0755, the pin's bytes, runnable.
#[test]
fn the_new_shape_lines_stand_their_files_where_the_host_reads_them() {
    let (_r, bin, share, adapter) = law_run("bootstrap-new-shape-runs", "v9.0.0", "x86_64");
    stands_at(&bin, &share, &[]);
    let pin = law_pin(b"the member");
    let holds = adapter::folder_holds(&adapter, &pin);
    assert!(holds, "the installer folder {adapter:?} fails the pin");
    let mode = |at: &Path| at.symlink_metadata().unwrap().permissions().mode();
    let m = mode(&adapter) & 0o777;
    assert_eq!(m, 0o755, "not the 0755 the install stands");
    for name in pin.files.keys() {
        let runs = mode(&adapter.join(name)) & 0o111 != 0;
        let data = name.ends_with(".wasm") || name.ends_with(".json");
        assert_eq!(runs, !data, "{name} runnable is {runs}");
    }
}

/// The flat shape of a tag before the new one, run whole: the named programs
/// land at BIN by their own names, `industry-adapter-files` stands at BIN
/// beside them, and no installer folder stands.
#[test]
fn the_flat_lines_carry_the_adapter_tar_beside_the_programs() {
    let (_r, bin, share, adapter) = law_run("bootstrap-flat-runs", "v2.1.0", "x86_64");
    stands_at(&bin, &share, &[adapter::ADAPTER_FILES]);
    assert!(!adapter.exists(), "no installer folder for the flat shape");
}

/// A machine of another kind on the new shape, run whole: no adapter step ran
/// and no adapter folder of the tag stands at all.
#[test]
fn the_arm_lines_run_no_adapter_step_and_stand_no_folder() {
    let (_r, bin, share, adapter) = law_run("bootstrap-arm-runs", "v9.0.0", "aarch64");
    stands_at(&bin, &share, &[]);
    assert!(!adapter.exists(), "an adapter folder stands on an arm host");
}

/// The flat shape on a machine of another kind: `industry-adapter-files` is
/// carried on x86_64 only, so BIN holds the programs and nothing else.
#[test]
fn the_flat_arm_lines_carry_no_adapter_tar() {
    let (_r, bin, share, adapter) = law_run("bootstrap-flat-arm-runs", "v2.1.0", "aarch64");
    stands_at(&bin, &share, &[]);
    assert!(!adapter.exists(), "no adapter folder for the flat arm");
}
