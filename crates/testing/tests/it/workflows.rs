//! The form of the workflows: what starts them, which job may write and on
//! what machine it runs, and how a release goes from the job that builds it to
//! the one job of known steps that signs and publishes it. Which results that
//! job waits for is held in industry-host's tests/it/host_release.rs. Read as
//! text, by the spaces before a line, as the files here are written; a file
//! written another way fails, and says so.
//!
//! A change of a workflow changes this file with it: a new event in EVENTS, a
//! job on a runner of the org that a pull request starts in the count of
//! those jobs, an action or its commit in CHECKOUT, UPLOAD, DOWNLOAD and
//! USES, a step of the build or the release in BUILDS or STEPS, and any
//! line of release.yml, a comment too, in KEPT. A row of KEPT that
//! differs is told whole.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The one machine a job with rights of its own names.
const HOSTED: &str = "ubuntu-24.04";

/// When a job that a pull request starts runs on a runner of the org.
const OF_OURS: &str = "github.event_name == 'push' || github.event.pull_request.head.repo.full_name == github.repository";

/// When verify.yml's job runs: on a label only for express-lane, and then as
/// the others.
const VERIFY_IF: &str = "(github.event.action != 'labeled' || github.event.label.name == 'express-lane') && (github.event_name == 'push' || github.event.pull_request.head.repo.full_name == github.repository)";

/// The one secret a gate's job may take, the private list of names that
/// scripts/check-generic.sh reads, as rights() sees its line.
const NAMES: &str = "GENERIC_NAMES:${{secrets.GENERIC_NAMES}}";

/// What may start a workflow.
const EVENTS: [&str; 2] = ["push:", "pull_request:"];

/// The one workflow a schedule starts, or a person by hand: it runs the tests
/// against the factory ahead of the pin, reports in its summary, and gates
/// nothing (tehas-app/tehas-industry#3459).
const AHEAD: &str = "factory-ahead.yml";
const AHEAD_EVENTS: [&str; 2] = ["schedule:", "workflow_dispatch:"];

/// The keys a workflow has, and the keys a job has.
const HEAD: [&str; 5] = ["name", "on", "permissions", "defaults", "concurrency"];
const OWN: [&str; 9] = [
    "needs",
    "if",
    "runs-on",
    "environment",
    "permissions",
    "timeout-minutes",
    "outputs",
    "env",
    "steps",
];

/// The jobs of a release.
const JOBS: [&str; 5] = ["proofs", "gate", "build", "release", HOPS];

/// The actions of a release, each at one commit, and what each job uses.
const CHECKOUT: &str = "actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803";
const UPLOAD: &str = "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9";
const DOWNLOAD: &str = "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333";
const USES: [&[&str]; 5] = [
    &[CHECKOUT],
    &[CHECKOUT],
    &[CHECKOUT, UPLOAD],
    &[CHECKOUT, DOWNLOAD],
    &[CHECKOUT],
];

/// The job that runs the hops from the released versions and the tests that need a
/// sandbox, in verify.yml and in release.yml. scripts/verify.sh leaves them to it
/// where a workflow names it.
const HOPS: &str = "hops";

/// Its steps after the checkout, by name and in their order.
const HOPS_STEPS: [&str; 6] = [
    COMMIT,
    "bubblewrap, and a sandbox that starts",
    "rust at the pinned version",
    "every hop, none left out",
    NEXTEST,
    "every test that needs a sandbox, none passed over",
];
const NEXTEST: &str = "cargo nextest at the pinned version";

/// How the branch of a batch's pull request begins: it gets the whole gate.
const BATCHES: [&str; 3] = ["train/", "choo-choore-", "epic-express-"];

/// The steps of the job that builds, by name and in their order.
const BUILDS: [&str; 10] = [
    COMMIT,
    "the tag is the program's version",
    "the count of lines that name GitHub",
    "minisign and zig at pinned versions",
    "rust at the pinned version",
    "the factory's tarball the adapter pin names",
    "fetch the tehas release the front's pin names",
    "build both architectures, static",
    "the packs go to the job that signs them",
    SUMS,
];

/// The steps of the job that releases, by name and in their order. The last
/// [`KEYED`] of them hold a key or the token; [`PLACE`] reads with the token
/// before anything of the build is there.
const STEPS: [&str; 11] = [
    PLACE,
    COMMIT,
    "the tag is the program's version",
    "the packs, from the job that built them",
    TAKE,
    "the installer, with this release's tag",
    "minisign at the pinned version",
    SIGN,
    STANDS,
    COPY,
    PUBLISH,
];
const KEYED: usize = 4;
const PLACE: &str = "the tag is a commit on main, or an alpha, a beta or a patch of an older minor on its minor's branch, pushed by an admin of the repository";
const COMMIT: &str = "the commit is the one the run is of";
const COPY: &str = "copy the release to object storage, where it downloads with no credential";
const PUBLISH: &str = "publish the release";
const SUMS: &str = "the sum of each pack";
const TAKE: &str = "the packs are the four the build gave the sums of";
const STANDS: &str = "nothing of this release stands yet, or the same bytes";
const SIGN: &str = "sign, and check each signature with the key in the tree";

/// The sum of the head of a release and of each part of each of its jobs, their
/// comments too.
const KEPT: [(&str, &str); 50] = [
    (
        "before the jobs",
        "0ad6c913fd8b1448ce67fec4190b3ce76fcfd58a1d395fc5bc401e3aa4d9b03a",
    ),
    (
        "proofs: before its steps",
        "1d2cb1ebc7dee38a045444ad441c9ad034c269e5692ee761d1e7197ccd706445",
    ),
    (
        "proofs: uses: actions/checkout",
        "980576152c6a374a458e9ada2c80fa6cdfc438981c1d0380dbc13ff135cdc62e",
    ),
    (
        "proofs: the commit is the one the run is of",
        "8ada106531bc3ef264529950c61beeadb534751072f2c30e9f5130c8207f9f89",
    ),
    (
        "proofs: Kani at the pinned version",
        "eccc1707aa3a002523026158502024b0e3f79240057ceb2104c48450a7ca839d",
    ),
    (
        "proofs: the proofs",
        "ba1bca9e960bd48b9b6b2c17bfcd0ebf1a494986f2258eff415b3592f560c5e3",
    ),
    (
        "gate: before its steps",
        "4459af68841524d46e8ffafc76cebddae530b8b467303db419e4b41e4f82fc2e",
    ),
    (
        "gate: uses: actions/checkout",
        "4f630420cf88bf21ae47e39dc365549512483646288e0c0ea3abdfd87356381d",
    ),
    (
        "gate: the tag is a commit on main, or an alpha, a beta or a patch of an older minor on its minor's branch, pushed by an admin of the repository",
        "d6e8a649151f5c8b0eaf40fbc36dfd4d6025e21fe6983455e70ef9411923f563",
    ),
    (
        "gate: the commit is the one the run is of",
        "8ada106531bc3ef264529950c61beeadb534751072f2c30e9f5130c8207f9f89",
    ),
    (
        "gate: the tag is the program's version",
        "57fd224ea100fa50e41dc25abe58916cdc902f241094443395f10304a2f9eaa0",
    ),
    (
        "gate: the tag of the Interface that Cargo.lock is held to",
        "ed6b8152728118c51047d58a2da39c71200a1c55946d61b00370b3cd6587ebca",
    ),
    (
        "gate: node at the pinned version",
        "8bbb452d5a097cb19ceecb7dbfa4fef2fb1f65c5ce9e3235cb19a19e5abb5f2e",
    ),
    (
        "gate: cargo nextest at the pinned version",
        "1696354ca8fc21d3db47e6a7c98e46c6c3df4849d97405fb50ecee02b86f0b5d",
    ),
    (
        "gate: the gate",
        "03c0bad40b0d60267067b11ee2850e18029269703147cb707fcde0288c29484a",
    ),
    (
        "gate: minisign at the pinned version",
        "e5842d1ea44d80221ac938c55582685c72af34ef43752cb6c58efc1b583f9c69",
    ),
    (
        "gate: the release's own checks",
        "3c5f6c9d82cbf65375dc5c5c23b887a0a797b282b9471c38297798652609d36d",
    ),
    (
        "build: before its steps",
        "79ff119fbab4e099711c8aad7a969de2b816084d4ee3814d2b0804aa6022dcb3",
    ),
    (
        "build: uses: actions/checkout",
        "980576152c6a374a458e9ada2c80fa6cdfc438981c1d0380dbc13ff135cdc62e",
    ),
    (
        "build: the commit is the one the run is of",
        "8ada106531bc3ef264529950c61beeadb534751072f2c30e9f5130c8207f9f89",
    ),
    (
        "build: the tag is the program's version",
        "80f43e6b45f50a95014604dd940526488ea4c92bf70dea04b7b2e81ecfa7c290",
    ),
    (
        "build: the count of lines that name GitHub",
        "be75c515034cf65851dfe0ee1c8b318d112b19dd21e98b29d5f25663c1928f40",
    ),
    (
        "build: minisign and zig at pinned versions",
        "65ee6b040d8f0233250204f3d0cfc10dc3232afb10968d52b0ccbff83c28dba7",
    ),
    (
        "build: rust at the pinned version",
        "31b16dda31aaaf747727b05f6b37986bf66c7e48f72d6c76c6656f141dde6875",
    ),
    (
        "build: the factory's tarball the adapter pin names",
        "b5aec53a0760072871a64239e546a1e5487da5f76d5f0f09a4bdaf90d35e6afc",
    ),
    (
        "build: fetch the tehas release the front's pin names",
        "2796c44e66253d398b21d85a65f00a8bd35616e0970fd77ddd35618bf55bc733",
    ),
    (
        "build: build both architectures, static",
        "68c9d5945ccb7b8606623167b2a48f56f38d67cf4d31be81a455d6b4c2d6cde8",
    ),
    (
        "build: the packs go to the job that signs them",
        "7c0d41da7f9fa207025e5f9ccf3aabc932d5410e106874b63bc928f49c84bbfb",
    ),
    (
        "build: the sum of each pack",
        "f19cdd06762e63cc6eb5e48892e22515c9435c86f1816188fb9521478487d11b",
    ),
    (
        "release: before its steps",
        "8ed1d3988152b1ed6e559209f74244c86e368384403058b610ccdb8adb8e6354",
    ),
    (
        "release: uses: actions/checkout",
        "4f630420cf88bf21ae47e39dc365549512483646288e0c0ea3abdfd87356381d",
    ),
    (
        "release: the tag is a commit on main, or an alpha, a beta or a patch of an older minor on its minor's branch, pushed by an admin of the repository",
        "d6e8a649151f5c8b0eaf40fbc36dfd4d6025e21fe6983455e70ef9411923f563",
    ),
    (
        "release: the commit is the one the run is of",
        "8ada106531bc3ef264529950c61beeadb534751072f2c30e9f5130c8207f9f89",
    ),
    (
        "release: the tag is the program's version",
        "dab0e69ec4c2432a7c6984b0a2ad81439c6a58c684687a19b0c76bf7ce2ce442",
    ),
    (
        "release: the packs, from the job that built them",
        "0d2c64ccb4a1bb5578b4c9c254481817a435c0438bb1c73c9c577cd39bc13d82",
    ),
    (
        "release: the packs are the four the build gave the sums of",
        "7df03724f19afc9ef5cd1fb60f0c0f232e09c8bcef79a0b4097be48b6877e1d7",
    ),
    (
        "release: the installer, with this release's tag",
        "8f96e3adbc0bd6ad9148294cc500bed63560f374dc0e5bc988790eb31f61dec7",
    ),
    (
        "release: minisign at the pinned version",
        "3f23b23aa068ea118a0c62acdb473ab20764bd862821aa27bda11ae587c48d96",
    ),
    (
        "release: sign, and check each signature with the key in the tree",
        "5e00d54a17b8ba8de3ff91ab6f73dad3f8d5215a72120312b48aa954100979c0",
    ),
    (
        "release: nothing of this release stands yet, or the same bytes",
        "c85c9c23af853d60f025dfaad035d79749c27accb1fe17392a00f3111d954913",
    ),
    (
        "release: copy the release to object storage, where it downloads with no credential",
        "e935950d51e16b2c8a78ff8657550c891a3dc9a072ee2dbb41ceea24d6869a33",
    ),
    (
        "release: publish the release",
        "795e46d7f0d401e03d6843068c6045eaf9e544365cd8c58f4978c2cbd0011803",
    ),
    (
        "hops: before its steps",
        "82ca2c73047949e06ec25c0a5fca7b6809b859b576047d0853f49abc12d806fc",
    ),
    (
        "hops: uses: actions/checkout",
        "980576152c6a374a458e9ada2c80fa6cdfc438981c1d0380dbc13ff135cdc62e",
    ),
    (
        "hops: the commit is the one the run is of",
        "8ada106531bc3ef264529950c61beeadb534751072f2c30e9f5130c8207f9f89",
    ),
    (
        "hops: bubblewrap, and a sandbox that starts",
        "221cf2d6715ad9888ec540e237916889bd3733ad6a8c52081796b6d43fba7040",
    ),
    (
        "hops: rust at the pinned version",
        "ff41c65d0c56000d279f9add157326e498a172c4395f5a3f84802adfc5e4d6c6",
    ),
    (
        "hops: every hop, none left out",
        "301e38f0bdc33ea0ea7992fa3b3babfc722a61c151736e273bc7e8c95b2c059d",
    ),
    (
        "hops: cargo nextest at the pinned version",
        "1696354ca8fc21d3db47e6a7c98e46c6c3df4849d97405fb50ecee02b86f0b5d",
    ),
    (
        "hops: every test that needs a sandbox, none passed over",
        "68ff439e5db82824248a1ac900cd6bb5a32f617be8cb6cbef75e3600f5b1e03b",
    ),
];

/// The names that the job that releases and its steps set in their environment.
const NAMED: [&str; 12] = [
    "TAG",
    "ACTOR",
    "PACKS",
    "SUMS",
    "INDUSTRY_MINISIGN_SECRET_KEY",
    "INDUSTRY_MINISIGN_PASSWORD",
    "RELEASES_ROOT",
    "RELEASES_REGION",
    "INDUSTRY_RELEASES_S3_ACCESS_KEY",
    "INDUSTRY_RELEASES_S3_SECRET_KEY",
    "GH_TOKEN",
    "REPO",
];

/// The names one step of that job leaves for the later ones.
const LEFT: [&str; 3] = ["DIST", "PRERELEASE", "MAKE_LATEST"];

/// The lines of that job that name a file of the repository.
const READS: [&str; 4] = [
    r#"version=$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/industry/Cargo.toml | head -1)"#,
    r#"[ "v$version" = "$TAG" ] || { echo "crates/industry is $version, the tag is $TAG" >&2; exit 1; }"#,
    r#"cp deploy/install "$DIST/install""#,
    r#"said=$(minisign -V -p deploy/minisign.pub -m "$f") ||"#,
];

/// Words by which a step would run a program of the repository.
const PROGRAMS: [&str; 11] = [
    "scripts/", "./", "cargo", "rustup", "python", "node", "npm", "bash", "source ", "eval",
    "chmod",
];

/// The four packs: the output of the build with its sum, its package and its
/// architecture.
const PACKS: [(&str, &str, &str); 4] = [
    ("industry_aarch64", "industry", "aarch64"),
    ("industry_x86_64", "industry", "x86_64"),
    ("tehas_industry_aarch64", "tehas-industry", "aarch64"),
    ("tehas_industry_x86_64", "tehas-industry", "x86_64"),
];

/// Every pack's file at `tag`.
fn packs(tag: &str) -> Vec<String> {
    let name =
        |(_, package, arch): &(&str, &str, &str)| format!("{package}-{tag}-linux-{arch}.tar.gz");
    PACKS.iter().map(name).collect()
}

struct Workflow {
    file: String,
    /// Its lines before the jobs. Here and in a job the comments are left out
    /// and the spaces before a line are kept.
    head: Vec<String>,
    /// The same with nothing left out.
    whole: Vec<String>,
    jobs: Vec<Job>,
}

struct Job {
    /// The file and the job, for what a failure says.
    at: String,
    name: String,
    lines: Vec<String>,
    /// The same with nothing left out.
    whole: Vec<String>,
}

impl Job {
    /// What the job itself says under a key, and not one of its steps.
    fn says(&self, key: &str) -> Option<&str> {
        let key = format!("    {key}:");
        self.lines
            .iter()
            .find_map(|l| l.strip_prefix(&key))
            .map(str::trim)
    }

    /// Whether it can write, has an environment or takes a secret other than
    /// [`NAMES`].
    fn has_rights(&self) -> bool {
        self.says("environment").is_some()
            || (self.lines.iter().any(|l| rights(l))
                || self.whole.iter().any(|l| l.contains("${{") && rights(l)))
    }

    /// The sum of each part of the job, whole: what stands before its steps,
    /// and each step.
    fn sums(&self) -> Vec<(String, String)> {
        let mut parts = vec![("before its steps", Vec::new())];
        for line in &self.whole {
            if let Some(step) = line.strip_prefix("      - ") {
                let name = step.strip_prefix("name: ").unwrap_or(step);
                parts.push((name.split('@').next().unwrap(), Vec::new()));
            }
            parts.last_mut().unwrap().1.push(line.as_str());
        }
        let named =
            |(part, lines): &(&str, Vec<&str>)| (format!("{}: {part}", self.name), sum(lines));
        parts.iter().map(named).collect()
    }

    /// Its steps, each with its lines, the first with its dash.
    fn steps(&self) -> Vec<Vec<&str>> {
        let from = self.lines.iter().position(|l| l == "    steps:");
        let from = from.unwrap_or_else(|| panic!("{}: it has steps", self.at));
        let mut steps: Vec<Vec<&str>> = Vec::new();
        for line in &self.lines[from + 1..] {
            if line.starts_with("      - ") {
                steps.push(Vec::new());
            }
            let step = steps.last_mut();
            step.unwrap_or_else(|| panic!("{}: a step has a dash: {line}", self.at))
                .push(line);
        }
        steps
    }

    /// The step of that name.
    fn step(&self, name: &str) -> Vec<&str> {
        let first = format!("      - name: {name}");
        let step = self.steps().into_iter().find(|s| s[0] == first);
        step.unwrap_or_else(|| panic!("{}: no step {name}", self.at))
    }

    /// The names of its steps after the checkout, which comes first and keeps
    /// no token. Where the job looks at the tag's place it takes the whole history.
    fn named(&self) -> Vec<String> {
        let steps = self.steps();
        let mut takes = vec!["        with:", "          persist-credentials: false"];
        if steps[1][0].ends_with(PLACE) {
            takes.push("          fetch-depth: 0");
        }
        assert_eq!(
            steps[0][1..],
            takes,
            "{}: the checkout keeps no token",
            self.at
        );
        let name = |s: &Vec<&str>| {
            s[0].strip_prefix("      - name: ")
                .unwrap_or(s[0])
                .to_owned()
        };
        steps[1..].iter().map(name).collect()
    }

    /// The script of a step, as the runner gives it to bash.
    fn script(&self, name: &str) -> String {
        let step = self.step(name);
        let run = step.iter().position(|l| *l == "        run: |");
        let run = run.unwrap_or_else(|| panic!("{}: {name} runs a script", self.at));
        step[run + 1..]
            .iter()
            .map(|l| format!("{}\n", &l[10..]))
            .collect()
    }
}

/// What stands between `${{` and `}}` in `lines`.
fn expressions(lines: &[&str]) -> Vec<String> {
    let of = |l: &&str| -> Vec<String> {
        let parts = l.split("${{").skip(1);
        parts
            .map(|p| p.split("}}").next().unwrap().trim().to_owned())
            .collect()
    };
    lines.iter().flat_map(of).collect()
}

/// GitHub reads the names in an expression in small letters and in capitals alike.
fn rights(line: &str) -> bool {
    let bare: String = line
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '"' | '\''))
        .collect();
    let small = bare.to_lowercase();
    small.contains(":write") || (small.contains("secrets") && bare != NAMES)
}

/// The lines under a key, up to the next one that stands as far left.
fn under<'a>(lines: &'a [String], key: &str) -> Vec<&'a str> {
    let left = key.len() - key.trim_start().len();
    let at = lines.iter().position(|l| l == key);
    lines[at.map_or(lines.len(), |at| at + 1)..]
        .iter()
        .take_while(|l| l.len() - l.trim_start().len() > left)
        .map(String::as_str)
        .collect()
}

/// Fails where one of `lines` stands at `left` and is no key of `known`.
fn only_keys(at: &str, lines: &[String], left: usize, known: &[&str]) {
    let mut keys = Vec::new();
    for line in lines {
        if line.len() - line.trim_start().len() <= left {
            let key = line.split(':').next().unwrap().trim_start();
            assert!(known.contains(&key), "{at}: a key not known here: {line}");
            assert!(!keys.contains(&key), "{at}: a key twice: {line}");
            keys.push(key);
        }
    }
}

fn read(file: &str) -> Workflow {
    let path = workspace_root().join(".github/workflows").join(file);
    let text = std::fs::read_to_string(path).unwrap();
    // YAML ends a line, and a comment with it, at characters where `lines` does not.
    let odd = |c: char| c != '\n' && (c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'));
    assert!(!text.contains(odd), "{file}: a character that is no text");
    for escape in ["\\x", "\\u", "\\U"] {
        assert!(
            !text.contains(escape),
            "{file}: a letter written as {escape}"
        );
    }
    let says = |l: &str| !l.trim().is_empty() && !l.trim_start().starts_with('#');
    let mut lines = text.lines().map(str::to_owned);
    let whole = lines.by_ref().take_while(|l| l != "jobs:");
    let whole: Vec<String> = whole.collect();
    let head: Vec<String> = whole.iter().filter(|l| says(l)).cloned().collect();
    only_keys(file, &head, 0, &HEAD);
    let mut jobs: Vec<Job> = Vec::new();
    for line in lines {
        if says(&line) && line.len() - line.trim_start().len() <= 2 {
            let name = line.strip_prefix("  ").and_then(|l| l.strip_suffix(':'));
            let name = name.unwrap_or_else(|| panic!("{file}: no job's name: {line}"));
            jobs.push(Job {
                at: format!("{file}, {name}"),
                name: name.to_owned(),
                lines: Vec::new(),
                whole: Vec::new(),
            });
        } else {
            let job = jobs.last_mut();
            let job = job.unwrap_or_else(|| panic!("{file}: a line before a job: {line}"));
            if says(&line) {
                job.lines.push(line.clone());
            }
            job.whole.push(line);
        }
    }
    assert!(!jobs.is_empty(), "{file} has jobs");
    for job in &jobs {
        only_keys(&job.at, &job.lines, 4, &OWN);
    }
    Workflow {
        file: file.to_owned(),
        head,
        whole,
        jobs,
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn every_workflow() -> Vec<Workflow> {
    let folder = std::fs::read_dir(workspace_root().join(".github/workflows")).unwrap();
    let mut files: Vec<String> = folder
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    files.iter().map(|f| read(f)).collect()
}

#[test]
fn a_push_or_a_pull_request_starts_a_workflow_and_nothing_else() {
    for flow in every_workflow() {
        let events: Vec<&str> = under(&flow.head, "on:")
            .into_iter()
            .filter(|l| !l.starts_with("   "))
            .collect();
        assert!(
            !events.is_empty(),
            "{}: `on:` stands alone on its line, with the events as keys under it",
            flow.file
        );
        if flow.file == AHEAD {
            let events: Vec<&str> = events.iter().map(|e| e.trim_start()).collect();
            assert_eq!(events, AHEAD_EVENTS, "{}", flow.file);
            continue;
        }
        for event in events {
            assert!(
                EVENTS.contains(&event.trim_start()),
                "{}: only push and pull_request start a workflow, not {event}",
                flow.file
            );
        }
    }
}

#[test]
fn only_the_job_that_releases_has_rights_and_it_runs_on_a_hosted_machine() {
    let mut with = Vec::new();
    for flow in every_workflow() {
        assert_eq!(
            under(&flow.head, "permissions:"),
            ["  contents: read"],
            "{}: a job that needs more than reading says so itself",
            flow.file
        );
        assert!(!flow.head.iter().any(|l| rights(l)), "{}", flow.file);
        let set = under(&flow.head, "defaults:");
        assert!(
            set == ["  run:", "    shell: bash"]
                || !flow.head.iter().any(|l| l.starts_with("defaults")),
            "{}: the one default is a step's shell, bash",
            flow.file
        );
        for job in &flow.jobs {
            if job.says("permissions").is_some() {
                let given = under(&job.lines, "    permissions:");
                assert!(
                    given == ["      contents: read"] || given == ["      contents: write"],
                    "{}: its permissions are contents, read or write: {given:?}",
                    job.at
                );
            }
            if job.has_rights() {
                assert_eq!(
                    job.says("runs-on"),
                    Some(HOSTED),
                    "{}: it can write, has an environment or takes a secret",
                    job.at
                );
                with.push(job.at.clone());
            }
        }
    }
    assert_eq!(
        with,
        ["release.yml, release"],
        "the jobs that can write, have an environment or take a secret"
    );
    let release = &read("release.yml").jobs[3];
    assert_eq!(release.says("environment"), Some("release"));
}

#[test]
fn a_pull_request_of_this_repository_starts_the_jobs_and_so_does_a_push() {
    let mut held = 0;
    for flow in every_workflow() {
        if !flow.head.iter().any(|l| l == "  pull_request:") {
            continue;
        }
        for job in &flow.jobs {
            if job.says("runs-on") != Some(HOSTED) {
                let verify = flow.file == "verify.yml";
                let when = if verify { VERIFY_IF } else { OF_OURS };
                assert_eq!(job.says("if"), Some(when), "{}", job.at);
                held += 1;
            }
        }
    }
    assert_eq!(held, 7, "the jobs a pull request starts");
}

/// The jobs `jigs` and `types` have these steps. Each program comes at one version,
/// from one address, and is held to its sum before anything is done with it.
#[test]
fn the_checkers_of_the_standard_are_held_to_their_sums_before_they_run() {
    let sum = "sha256sum -c -";
    let gets: [(&str, &str, &[&str]); 3] = [
        (
            "jigs",
            "tehas-jig at the pinned version",
            &["curl -q ", sum, "chmod 755 ", "--version"],
        ),
        (
            "types",
            "mypy at the pinned version",
            &["curl -q ", sum, "--without-pip", "--require-hashes"],
        ),
        (
            "types",
            "shellcheck at the pinned version",
            &["curl -q ", sum, "tar -xJf ", "--version"],
        ),
    ];
    let runs: [(&str, &[&str], &[&str]); 2] = [
        ("jigs", &["tehas-jig check"], &["tehas-jig check"]),
        (
            "types",
            &["mypy, strict", "shellcheck"],
            &["mypy --strict ", "shellcheck -x "],
        ),
    ];
    for (name, last, commands) in runs {
        let flow = read(&format!("{name}.yml"));
        let [job] = &flow.jobs[..] else {
            panic!("{}: one job", flow.file);
        };
        assert_eq!(job.name, name);
        let own = gets.iter().filter(|(of, ..)| *of == name);
        let mut steps: Vec<&str> = own.map(|(_, step, _)| *step).collect();
        steps.extend(last);
        assert_eq!(job.named(), steps, "{}", job.at);
        for (step, command) in last.iter().zip(commands) {
            let step = job.step(step).join("\n");
            assert!(step.contains(command), "{}: {step}", job.at);
        }
        for line in &job.lines {
            assert!(!line.contains("|| true"), "{}: {line}", job.at);
            assert!(!line.contains("continue-on-error"), "{}: {line}", job.at);
        }
    }
    for (name, step, order) in gets {
        let flow = read(&format!("{name}.yml"));
        let script = flow.jobs[0].script(step);
        assert_eq!(script.matches("curl ").count(), 1, "{step}: {script}");
        let at = order.iter().map(|word| {
            let at = script.find(word);
            at.unwrap_or_else(|| panic!("{step}: no {word}: {script}"))
        });
        let at: Vec<usize> = at.collect();
        assert!(at.is_sorted(), "{step}: {order:?} in this order: {script}");
    }
}

#[test]
fn the_gate_of_a_release_runs_every_check_and_nothing_goes_on_past_a_failure() {
    let flow = read("release.yml");
    let names: Vec<&str> = flow.jobs.iter().map(|j| j.name.as_str()).collect();
    assert_eq!(names, JOBS);
    for (job, uses) in flow.jobs.iter().zip(USES) {
        let used: Vec<&str> = job
            .lines
            .iter()
            .filter_map(|l| {
                l.trim_start()
                    .trim_start_matches("- ")
                    .strip_prefix("uses: ")
            })
            .map(|l| l.split(" #").next().unwrap())
            .collect();
        assert_eq!(used, uses, "{}", job.at);
        for line in job.steps().concat() {
            let key = line
                .strip_prefix("      - ")
                .or(line.strip_prefix("        "));
            let key = key.expect("a line of a step").split(':').next().unwrap();
            assert!(
                key.starts_with(' ') || ["name", "id", "uses", "with", "env", "run"].contains(&key),
                "{}: a step runs always and stops the job when it fails: {line}",
                job.at
            );
        }
    }
    let gate = &flow.jobs[1];
    assert_eq!(gate.says("if"), None, "the gate runs for every tag");
    assert_eq!(
        gate.step("the gate"),
        [
            "      - name: the gate",
            "        env:",
            "          INDUSTRY_VERIFY_BASE: HEAD",
            "        run: |",
            "          case $TAG in",
            "            *-alpha.*) INDUSTRY_HOPS_JOB=hops scripts/verify.sh --alpha ;;",
            "            *) INDUSTRY_HOPS_JOB=hops scripts/verify.sh ;;",
            "          esac",
        ]
    );
    assert_eq!(
        gate.step("the release's own checks")[1..],
        ["        run: scripts/pack-release_test.sh"]
    );
    // Without the tag, or without its variable, xtask's test of the pin
    // passes over Cargo.lock.
    let pin = "the tag of the Interface that Cargo.lock is held to";
    let at = |name: &str| gate.named().iter().position(|n| n == name);
    assert!(at(pin).is_some() && at(pin) < at("the gate"), "{pin}");
    assert_eq!(
        gate.script(pin),
        "cargo update -p tehas-interface-pages --dry-run\n\
         echo \"INDUSTRY_TEST_PIN=1\" >> \"$GITHUB_ENV\"\n"
    );
}

/// The hops, and the tests that need a sandbox, run in a job of their own wherever
/// scripts/verify.sh is told that they do: for the same events, on a machine where a
/// sandbox starts, all of them, and none passed over.
#[test]
fn what_needs_a_sandbox_runs_in_the_job_that_the_gate_leaves_it_to() {
    let (verify, release) = (read("verify.yml"), read("release.yml"));
    let of = |flow: &Workflow| {
        let mut jobs = flow.jobs.iter().filter(|j| j.name == HOPS);
        let job = jobs.next().unwrap_or_else(|| panic!("{}", flow.file));
        assert_eq!(job.says("runs-on"), Some(HOSTED), "{}", job.at);
        assert_eq!(job.says("needs"), None, "{}: it waits for nobody", job.at);
        assert_eq!(job.named(), HOPS_STEPS, "{}", job.at);
        assert_eq!(
            job.step(HOPS_STEPS[3])[1..],
            [
                "        env:",
                "          MW_REQUIRE_SANDBOX: 1",
                "        run: cargo run -q -p xtask --locked -- hop",
            ],
            "{}",
            job.at
        );
        assert_eq!(
            job.step(HOPS_STEPS[5])[1..],
            [
                "        env:",
                "          MW_REQUIRE_SANDBOX: 1",
                "        run: cargo run -q -p xtask --locked -- sandboxed",
            ],
            "{}",
            job.at
        );
        // The runner of the tests is the one of the gate.
        assert_eq!(
            job.step(NEXTEST),
            verify.jobs[0].step(NEXTEST),
            "{}",
            job.at
        );
        for line in &job.lines {
            assert!(!line.contains("|| true"), "{}: {line}", job.at);
            assert!(!line.contains("continue-on-error"), "{}: {line}", job.at);
        }
        let steps = job.steps().concat();
        let steps: Vec<String> = steps.into_iter().map(str::to_owned).collect();
        (job.says("if").map(str::to_owned), steps)
    };
    let ((when, here), (always, there)) = (of(&verify), of(&release));
    assert_eq!(here, there, "the job is the same in both");
    assert_eq!(always, None, "the job runs for every tag");
    let begins = BATCHES.map(|b| format!("startsWith(github.head_ref, '{b}')"));
    let whole = format!(
        "{} && (github.event_name == 'push' || {})",
        VERIFY_IF,
        begins.join(" || ")
    );
    assert_eq!(when.as_deref(), Some(&whole[..]), "verify.yml, {HOPS}");
    let batches = BATCHES.map(|b| format!("pull_request:{b}*")).join(" | ");
    assert_eq!(
        verify.jobs[0].script("scripts/verify.sh"),
        format!(
            "case \"$EVENT:$HEAD_REF\" in\n  \
             {batches}) INDUSTRY_HOPS_JOB={HOPS} scripts/verify.sh ;;\n  \
             pull_request:*) scripts/verify.sh --changed ;;\n  \
             *) INDUSTRY_HOPS_JOB={HOPS} scripts/verify.sh ;;\n\
             esac\n"
        )
    );
    // Nobody else says that a job has them.
    for flow in every_workflow() {
        let said = flow
            .whole
            .iter()
            .chain(flow.jobs.iter().flat_map(|j| &j.lines));
        let said = said.filter(|l| l.contains("INDUSTRY_HOPS_JOB")).count();
        let known = match &flow.file[..] {
            "verify.yml" => 2,
            "release.yml" => 2,
            _ => 0,
        };
        assert_eq!(said, known, "{}", flow.file);
    }
}

/// The names list goes last, whatever the steps before it did. The oracle of
/// the pages is no step here: it is the Interface's, in its own gate.
#[test]
fn the_names_list_is_removed_last() {
    let verify = &read("verify.yml").jobs[0];
    let steps = verify.steps();
    let last = [
        "      - name: remove the names list",
        "        if: always()",
        "        run: rm -f scripts/check-generic.names",
    ];
    assert_eq!(steps.last().unwrap()[..], last, "{}", verify.at);
}

/// The head of a release, and each of its jobs in its parts: what stands before
/// its steps, and each step, with its comments.
#[test]
fn each_part_of_a_release_is_the_one_kept_here() {
    let flow = read("release.yml");
    let row = |(name, sum): (&str, &str)| format!("    ({name:?}, {sum:?}),\n");
    let head: Vec<&str> = flow.whole.iter().map(String::as_str).collect();
    let mut found = vec![("before the jobs".to_owned(), sum(&head))];
    found.extend(flow.jobs.iter().flat_map(Job::sums));
    let found: Vec<String> = found.iter().map(|(n, s)| row((n, s))).collect();
    let kept = KEPT.map(row);
    let new: String = found
        .iter()
        .filter(|r| !kept.contains(r))
        .cloned()
        .collect();
    let old: String = kept
        .iter()
        .filter(|r| !found.contains(r))
        .cloned()
        .collect();
    assert!(
        found == kept,
        "release.yml does not say what KEPT in this file holds. Is the change \
         meant, write these rows there, in the order of the workflow:\n{new}\
         in place of these:\n{old}"
    );
}

/// The sha256 of a step's lines.
fn sum(step: &[&str]) -> String {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = child.stdin.take().unwrap();
    to.write_all(step.join("\n").as_bytes()).unwrap();
    drop(to);
    let said = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    said.split(' ').next().unwrap().to_owned()
}

/// Every job of a release, whatever its name, compares its checkout with the run's
/// commit before it runs anything of the repository, and stops for another. The gate
/// and the job that releases look first where the tag stands. All but the proofs look
/// at the tag's version.
#[test]
fn every_job_of_a_release_works_on_the_tagged_commit() {
    let flow = read("release.yml");
    let tag = "the tag is the program's version";
    let look = flow.jobs[1].script(tag);
    let lines: Vec<&str> = look.lines().collect();
    assert!(
        lines.len() == 3 && lines[0].starts_with("[[ $TAG =~ ^v[0-9]+"),
        "{look}"
    );
    assert!(
        lines[2].starts_with(r#"[ "v$version" = "$TAG" ] || {"#),
        "{look}"
    );
    for line in [lines[0], lines[2]] {
        assert!(line.ends_with(" >&2; exit 1; }"), "{line}");
    }
    let first: [&[&str]; 5] = [
        &[COMMIT],
        &[PLACE, COMMIT, tag],
        &[COMMIT, tag],
        &[PLACE, COMMIT, tag],
        &[COMMIT],
    ];
    for (job, first) in flow.jobs.iter().zip(first) {
        assert_eq!(job.named()[..first.len()], *first, "{}", job.at);
        if first.contains(&tag) {
            assert!(job.script(tag).starts_with(&look), "{}", job.at);
        }
    }
    let at = Folder::new("workflows-commit");
    at.stand_in("git", "[ \"$*\" = 'rev-parse HEAD' ] && echo \"$HERE\"");
    for job in &flow.jobs {
        assert_eq!(job.step(COMMIT).len(), 3, "{}", job.at);
        let script = job.script(COMMIT);
        for (here, well) in [(ONE, true), (TWO, false), ("", false)] {
            let (ended, said) = at.runs(&script, &[("GITHUB_SHA", ONE), ("HERE", here)]);
            assert_eq!(ended, well, "{}: {here}: {said}", job.at);
        }
    }
}

/// No step of a workflow has a name twice, and one that uses an action says what the
/// action is given and nothing else: no environment.
#[test]
fn each_step_has_its_own_name_and_an_action_has_no_environment() {
    for flow in every_workflow() {
        for job in &flow.jobs {
            let steps = job.steps();
            let mut names: Vec<&str> = steps.iter().map(|s| s[0]).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), steps.len(), "{}: a name twice", job.at);
            for step in steps {
                let keys = step.iter().filter_map(|l| {
                    let key = l.strip_prefix("      - ").or(l.strip_prefix("        "));
                    key.filter(|k| !k.starts_with(' '))
                });
                let keys: Vec<&str> = keys.map(|k| k.split(':').next().unwrap()).collect();
                if keys.contains(&"uses") {
                    let known = ["name", "id", "uses", "with"];
                    let all = keys.iter().all(|k| known.contains(k));
                    assert!(all, "{}: {}: {keys:?}", job.at, step[0]);
                }
            }
        }
    }
}

const ONE: &str = "1111111111111111111111111111111111111111";
const TWO: &str = "2222222222222222222222222222222222222222";

/// A folder of a test's own, where stand-ins come before the programs of the computer.
struct Folder(testing::TestDir);

impl Folder {
    fn new(name: &str) -> Folder {
        let at = testing::TestDir::new(name);
        std::fs::create_dir_all(at.join("bin")).unwrap();
        Folder(at)
    }

    /// Puts `script` in the place of the program `name`.
    fn stand_in(&self, name: &str, script: &str) {
        let path = self.0.join("bin").join(name);
        std::fs::write(&path, format!("#!/bin/bash\n{script}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Runs `script` here as the runner does, with the stand-ins before the programs of
    /// the computer: whether it ended well, and what it said.
    fn runs(&self, script: &str, env: &[(&str, &str)]) -> (bool, String) {
        let path = std::env::var("PATH").unwrap();
        let out = Command::new("bash")
            .args(["--noprofile", "--norc", "-eo", "pipefail", "-c", script])
            .current_dir(&*self.0)
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .envs(env.iter().copied())
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(said).unwrap())
    }
}

/// The token that the stand-ins look for, and what one that asks GitHub does first: the
/// token comes in on standard input and is no argument.
const TOKEN: &str = "made-up-token";
const ASKS: &str = r#"[[ $* != *made-up-token* ]] || { echo "the token is an argument" >&2; exit 90; }
[ "$(cat)" = 'header = "Authorization: Bearer made-up-token"' ] || { echo "no token" >&2; exit 91; }
"#;

/// Where a tag stands: tag, commit, main, the branch of a minor and its commit, the
/// published finals, and whether it goes on.
type Place<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, bool);

/// A commit on main has any tag, and one elsewhere none. On its minor's branch it has an
/// alpha's or a beta's, and a patch's once main holds a tag of a higher minor, an alpha's
/// too, and the patch holds the last published final of its own. A commit that holds a
/// tag of a higher minor has none of a lower one.
#[test]
fn a_release_is_of_a_commit_on_main_or_on_its_minors_branch() {
    let at = Folder::new("workflows-stands");
    let answers = r#"case "$*" in
  *"/$REPO/collaborators/$ACTOR/permission") [ "$ROLE" != none ] || exit 22; printf '{"permission": "%s"}' "$ROLE" ;;
  *"/$REPO/releases?per_page=100&page=1") [ "$FINALS" != none ] || exit 22; printf '%s' "$FINALS" ;;
  *"/$REPO/releases?per_page=100&page=2") echo '[]' ;;
  *) exit 22 ;;
esac"#;
    at.stand_in("curl", &format!("{ASKS}{answers}"));
    let git = "git init -q . && git config user.name a && git config user.email a@example.com
        new() { git commit -q --allow-empty -m \"$1\"; git update-ref \"refs/at/$1\" HEAD; [ $# = 1 ] || git tag -a -m x \"$2\"; }
        on() { git checkout -q --detach \"refs/at/$1\"; }
        new base; new first v2.3.0; new seed v2.4.0-alpha.0.1; new early v2.4.0-alpha.1; new candidate v2.4.0-rc.1
        new second v2.4.0; new ninth v2.9.0; new tenth v2.10.0
        on first; new patch v2.3.1; new next v2.3.10; on first; new again
        on ninth; new patch-9; on tenth; new patch-10; on base; new other";
    let (made, said) = at.runs(git, &[]);
    assert!(made, "{said}");
    let run = |look: &str, (tag, commit, main, branch, finals, _): Place, who: (&str, &str)| {
        let (line, tip) = branch.split_once(' ').unwrap();
        let put = format!(
            "git for-each-ref --format='delete %(refname)' refs/remotes | git update-ref --stdin
             git update-ref refs/remotes/origin/main refs/at/{main}
             git update-ref refs/remotes/origin/{line} refs/at/{tip}
             git checkout -q --detach refs/at/{commit}"
        );
        let (out, said) = at.runs(&put, &[]);
        assert!(out, "{said}");
        let row = |t: &str| {
            let (t, kind) = t.split_once('=').unwrap_or((t, ""));
            let (draft, pre) = (kind == "draft", t.contains('-') || kind == "prerelease");
            format!(r#"{{"tag_name": "{t}", "draft": {draft}, "prerelease": {pre}}}"#)
        };
        let list = finals.split(' ').map(row).collect::<Vec<_>>().join(", ");
        let list = match finals {
            "none" | "{}" => finals.to_owned(),
            "" => "[]".to_owned(),
            _ => format!("[{list}]"),
        };
        let env = [
            ("TAG", tag),
            ("ACTOR", who.0),
            ("ROLE", who.1),
            ("REPO", "o/r"),
            ("GH_TOKEN", TOKEN),
            ("FINALS", &list),
        ];
        at.runs(look, &env)
    };
    let person = ("person-1", "admin");
    let (own, both) = ("v2.3 next", "v2.3.0 v2.3.1 v2.4.0");
    let places: [Place; 45] = [
        ("v2.3.0", "first", "second", own, "none", true),
        ("v2.4.0-rc.1", "candidate", "tenth", own, "none", true),
        ("v2.4.0-alpha.1", "early", "second", own, "none", true),
        ("v2.3.2-alpha.1", "next", "first", own, "none", true),
        ("v2.3.2-beta.2", "next", "first", own, "none", true),
        ("v2.4.0-alpha.1", "next", "first", own, "none", false),
        ("v2.3.2-alpha.1", "other", "tenth", own, "none", false),
        // A patch, once main holds a tag of a higher minor.
        ("v2.3.1", "patch", "first", own, "v2.3.0", false),
        ("v2.3.1", "patch", "early", own, "v2.3.0", true),
        ("v2.3.1", "patch", "candidate", own, "v2.3.0", true),
        ("v2.3.1-rc.1", "patch", "candidate", own, "v2.3.0", true),
        ("v2.3.1", "patch", "second", own, "v2.3.0 v2.4.0", true),
        (
            "v2.9.1",
            "patch-9",
            "ninth",
            "v2.9 patch-9",
            "v2.9.0",
            false,
        ),
        ("v2.9.1", "patch-9", "tenth", "v2.9 patch-9", "v2.9.0", true),
        (
            "v2.10.1",
            "patch-10",
            "ninth",
            "v2.10 patch-10",
            "v2.10.0",
            false,
        ),
        (
            "v2.10.1",
            "patch-10",
            "tenth",
            "v2.10 patch-10",
            "v2.10.0",
            false,
        ),
        ("v2.3.1", "patch", "second", "v2.4 next", "v2.3.0", false),
        // The first final of a minor stands on main alone.
        ("v2.3.0", "patch", "second", own, "v2.3.0", false),
        ("v2.3.0-rc.1", "patch", "second", own, "v2.3.0", false),
        ("v2.4.1", "patch", "tenth", own, "v2.4.0", false),
        ("v2.4.1", "patch", "tenth", "v2.4 second", "v2.4.0", false),
        // It holds the last published final of its minor.
        ("v2.3.1", "other", "second", "v2.3 other", "v2.3.0", false),
        ("v2.3.2", "next", "second", own, both, true),
        ("v2.3.2", "again", "second", "v2.3 again", both, false),
        ("v2.3.1", "patch", "second", own, both, true),
        ("v2.3.11", "next", "second", own, "v2.3.9 v2.3.10", true),
        ("v2.3.1", "patch", "second", own, "v2.4.0", false),
        ("v2.3.1", "patch", "second", own, "v2.3.0-rc.1", false),
        // What cannot be read stops it.
        ("v2.3.1", "patch", "second", own, "", false),
        ("v2.3.1", "patch", "second", own, "none", false),
        ("v2.3.1", "patch", "second", own, "{}", false),
        ("v2.3.01", "patch", "second", own, "v2.3.0", false),
        // Main is on a later minor from its first tag, one before the first alpha too.
        ("v2.3.1", "patch", "seed", own, "v2.3.0", true),
        ("v2.3.1-rc.1", "patch", "seed", own, "v2.3.0", true),
        // A commit that holds a tag of a higher minor has none of a lower one.
        ("v2.3.0", "seed", "second", own, "none", false),
        ("v2.3.1", "early", "second", own, "v2.3.0", false),
        ("v2.3.1", "early", "first", "v2.3 early", "v2.3.0", false),
        (
            "v2.3.1-alpha.1",
            "early",
            "first",
            "v2.3 early",
            "v2.3.0",
            false,
        ),
        ("v2.9.1", "tenth", "tenth", own, "v2.9.0", false),
        ("v2.10.1", "tenth", "tenth", own, "none", true),
        // A tag of another shape stands nowhere.
        ("v2.10.0-other.1", "tenth", "tenth", own, "none", false),
        ("v2.10", "tenth", "tenth", own, "none", false),
        (
            "v2.3.1",
            "patch",
            "second",
            own,
            "v2.3.0 v2.3.10=draft",
            true,
        ),
        (
            "v2.3.1",
            "patch",
            "second",
            own,
            "v2.3.0 v2.3.10=prerelease",
            true,
        ),
        ("v2.3.1", "patch", "second", own, "v2.3.0=draft", false),
    ];
    let people = [
        ("person-1", "write"),
        ("person-1", "none"),
        ("", "admin"),
        ("made-up[bot]", "admin"),
    ];
    let flow = read("release.yml");
    for job in [&flow.jobs[1], &flow.jobs[3]] {
        let look = job.script(PLACE);
        assert!(look.lines().any(|l| l.trim() == PLAIN), "{}", job.at);
        for ask in ["git merge-base", "git tag", "git show-ref"] {
            assert!(!look.contains(ask), "{}: {ask} by itself", job.at);
        }
        for place in places {
            let (ended, said) = run(&look, place, person);
            assert_eq!(ended, place.5, "{}: {place:?}: {said}", job.at);
        }
        // The person who sees the tag stand there reads why it does not count.
        let (_, said) = run(&look, places[26], person);
        assert!(said.contains("v2.3.0 is not published"), "{said}");
        for who in people {
            let (ended, said) = run(&look, places[0], who);
            assert!(!ended, "{}: {who:?}: {said}", job.at);
        }
        // One who can put it right reads how.
        let (_, said) = run(&look, places[23], person);
        let words = "merge the tag v2.3.1 into v2.3, not main, and tag the next version";
        assert!(said.contains(words), "{said}");
        // A tag that has a missing branch's whole name is not that branch.
        let named = "refs/remotes/origin/v2.3";
        let (made, said) = at.runs(&format!("git tag {named} refs/at/next"), &[]);
        assert!(made, "{said}");
        for (tag, finals) in [("v2.3.2-alpha.1", "none"), ("v2.3.2", both)] {
            let place = (tag, "next", "second", "v9.9 base", finals, false);
            let (ended, said) = run(&look, place, person);
            assert!(!ended, "{}: {tag} without its branch: {said}", job.at);
            let taken = format!("git merge-base --is-ancestor HEAD {named}");
            let (taken, said) = at.runs(&taken, &[]);
            assert!(taken, "git alone takes the tag for the branch: {said}");
        }
        assert!(at.runs(&format!("git tag -d {named}"), &[]).0);
        // Nor is a tag with the whole name of a final's missing tag that final.
        let place = ("v2.3.11", "next", "second", own, "v2.3.0 v2.3.10", true);
        let (ended, said) = run(&look, place, person);
        assert!(ended, "{}: the final's own tag is there: {said}", job.at);
        let gone = "git update-ref refs/kept/last refs/tags/v2.3.10 && git tag -d v2.3.10 &&
             git tag refs/tags/v2.3.10 refs/at/next";
        let (made, said) = at.runs(gone, &[]);
        assert!(made, "{said}");
        let (ended, said) = run(&look, place, person);
        assert!(!ended, "{}: without the final's own tag: {said}", job.at);
        let words = "v2.3.11 does not hold the last published final of v2.3 (v2.3.10)";
        assert!(said.contains(words), "{said}");
        let taken = "git merge-base --is-ancestor 'refs/tags/v2.3.10^{commit}' HEAD";
        let (taken, said) = at.runs(taken, &[]);
        assert!(taken, "git alone takes the one tag for the other: {said}");
        let back =
            "git tag -d refs/tags/v2.3.10 && git update-ref refs/tags/v2.3.10 refs/kept/last";
        let (made, said) = at.runs(back, &[]);
        assert!(made, "{said}");
        // Tags that cannot be read stop it on main too.
        at.stand_in(
            "git",
            "for a; do [ \"$a\" != --merged ] || exit 1; done; PATH=${PATH#*:} exec git \"$@\"",
        );
        let (ended, said) = run(&look, places[0], person);
        assert!(!ended, "{}: tags that cannot be read: {said}", job.at);
        assert!(said.contains("cannot read the tags"), "{said}");
        std::fs::remove_file(at.0.join("bin/git")).unwrap();
        // What an earlier run left in the clone puts no commit on main.
        let place = ("v9.0.0", "other", "second", own, "none", false);
        for (forge, back) in [
            (
                "git replace --graft refs/at/second refs/at/other",
                "git replace -d $(git rev-parse refs/at/second)",
            ),
            (
                "echo $(git rev-parse refs/at/second refs/at/other) >.git/info/grafts",
                "rm .git/info/grafts",
            ),
        ] {
            let seen = "git merge-base --is-ancestor refs/at/other refs/at/second";
            let (forged, said) = at.runs(&format!("{forge}\n{seen}"), &[]);
            assert!(forged, "{forge}: {said}");
            let (ended, said) = run(&look, place, person);
            assert!(!ended, "{}: {forge}: {said}", job.at);
            assert!(at.runs(back, &[]).0, "{back}");
        }
        assert!(at.runs("git tag -l 'v*' | xargs git tag -d", &[]).0);
        let (ended, said) = run(&look, places[11], person);
        assert!(!ended, "{}: a clone without tags: {said}", job.at);
        let tags = "git tag -a -m x v2.3.0 refs/at/first; git tag -a -m x v2.4.0-alpha.0.1 refs/at/seed; git tag -a -m x v2.4.0-rc.1 refs/at/candidate
            git tag -a -m x v2.4.0-alpha.1 refs/at/early; git tag -a -m x v2.4.0 refs/at/second
            git tag -a -m x v2.9.0 refs/at/ninth; git tag -a -m x v2.10.0 refs/at/tenth; git tag -a -m x v2.3.1 refs/at/patch; git tag -a -m x v2.3.10 refs/at/next";
        assert!(at.runs(tags, &[]).0);
    }
}

/// git as the look where the tag stands asks it: by the commits themselves.
const PLAIN: &str = "GIT_GRAFT_FILE=/dev/null git --no-replace-objects -c core.commitGraph=false -c advice.graftFileDeprecated=false \"$@\"";

/// Each call of curl goes where it says: none passes over a certificate, by a proxy or by
/// settings kept in a file, and one that an answer may send on stays at https. In a
/// release the token goes in on standard input, no answer sends it on, and there and in
/// its gate each call begins with `-q`, the one place where it keeps curl from the file
/// of settings in the home folder. A question to GitHub has an end, 60 seconds.
#[test]
fn the_calls_of_a_workflow_go_where_they_say() {
    for flow in every_workflow() {
        for job in &flow.jobs {
            let text = job.lines.join("\n").replace("\\\n", " ");
            for line in text.lines() {
                let small = line.to_lowercase();
                for word in ["prox", "curlrc", "curl_home", "--ins"] {
                    assert!(!small.contains(word), "{}: {line}", job.at);
                }
                if flow.file == "release.yml" && line.contains("$GH_TOKEN") {
                    let sent = r#"printf 'header = "Authorization: Bearer %s"\n' "$GH_TOKEN" | curl -q -sS "#;
                    let one = line.split_whitespace().collect::<Vec<_>>().join(" ");
                    assert!(
                        one.contains(sent) && one.contains(" -K - "),
                        "{}: {line}",
                        job.at
                    );
                    assert_eq!(line.matches("GH_TOKEN").count(), 1, "{}: {line}", job.at);
                }
                let words: Vec<&str> = line.split_whitespace().collect();
                // Behind a `#` stands a comment.
                let said = words.iter().take_while(|w| **w != "#");
                for (at, word) in said.enumerate() {
                    if ["release.yml", "verify.yml", "jigs.yml", "types.yml", AHEAD]
                        .contains(&&*flow.file)
                        && word.rsplit(['(', '"', '`', '=', ';']).next() == Some("curl")
                    {
                        let next = words.get(at + 1);
                        assert_eq!(next, Some(&"-q"), "{}: {line}", job.at);
                    }
                }
                let call = |w: &&str| {
                    ["curl", "github"]
                        .iter()
                        .any(|c| w.trim_start_matches(|c| "$(\"".contains(c)).ends_with(c))
                };
                let Some(from) = words.iter().position(call) else {
                    continue;
                };
                let given = words[from..].iter().skip(1).take_while(|w| **w != "|");
                let given: Vec<&str> = given.copied().collect();
                let has = |letter: char| {
                    let short = |w: &&str| w.starts_with('-') && !w.starts_with("--");
                    given
                        .iter()
                        .filter(|w| short(w))
                        .any(|w| w.contains(letter))
                };
                assert!(!has('k') && !has('x'), "{}: {line}", job.at);
                let asks = ["api.github.com", "uploads.github.com", "$api"];
                if flow.file == "release.yml" && asks.iter().any(|a| line.contains(a)) {
                    let by =
                        words[from].ends_with("github") || line.contains(r#""$GH_TOKEN" | curl "#);
                    assert!(by, "{}: a question without `github`: {line}", job.at);
                    let sends = ["-X", "--data-binary"].iter().any(|w| given.contains(w));
                    let time = given.windows(2).any(|w| w == ["--max-time", "60"]);
                    assert!(
                        sends || time,
                        "{}: a question without a time: {line}",
                        job.at
                    );
                }
                if has('L') || given.iter().any(|w| w.starts_with("--loc")) {
                    let https = given.windows(2).any(|w| w == ["--proto", "'=https'"]);
                    let token = has('K') || words[from].ends_with("github");
                    let release = flow.file == "release.yml";
                    assert!(https && !(release && token), "{}: {line}", job.at);
                }
            }
        }
    }
}

/// curl as the steps that copy and publish call it. GitHub says for the tag's commit
/// the next line of `answers`; every other call that sends something is a line of
/// `sent`, and the storage gives back what was put there.
const SENDS: &str = r#"[[ $* != *made-up-token* ]] || exit 90
asks() { [ "$(cat)" = 'header = "Authorization: Bearer made-up-token"' ] || exit 91; }
all="$*" out='' put='' url='' code=''
while [ $# -gt 0 ]; do
  case $1 in -o) out=$2; shift ;; -T) put=$2; shift ;; -w) code=1; shift ;; https:*) url=$1 ;; esac
  shift
done
case $url in
  *"/$REPO/commits/refs/tags/$TAG")
    asks; [[ $all == *application/vnd.github.sha* ]] || exit 22
    answer=$(head -n 1 answers); sed -i 1d answers
    [ "$answer" != none ] || exit 22
    printf '%s' "$answer" ;;
  https://storage/*)
    kept=storage/$(tr / _ <<<"${url#https://storage/}")
    if [ -n "$put" ]; then
      cat >/dev/null; mkdir -p storage; cp "$put" "$kept"; echo "put ${url#https://storage/}" >>sent
    elif [ -e "$kept" ]; then
      cat "$kept" >"${out:-/dev/stdout}"; [ -z "$code" ] || printf 200
    else
      [ -n "$code" ] || exit 22
      printf 404
    fi ;;
  *) asks; echo $all >>sent; echo '{"id": 7}' ;;
esac"#;

/// Before [`SENDS`]: the storage does not take the file that REFUSED names.
const REFUSES: &str = r#"[[ -z $REFUSED || "$* " != *" -T $DIST/$REFUSED "* ]] || { cat >/dev/null; exit 22; }
"#;

/// Runs `script`, a step that sends, over a release of `files`: whether it ended well,
/// what it said and what it sent. The storage takes all but `refused`, and `latest`
/// names there what is given, if anything.
fn sends(
    script: &str,
    files: &[&str],
    refused: &str,
    answers: &[&str],
    latest: &str,
) -> (bool, String, String) {
    let at = Folder::new("workflows-sends");
    at.stand_in("curl", &format!("{REFUSES}{SENDS}"));
    if !latest.is_empty() {
        std::fs::create_dir(at.0.join("storage")).unwrap();
        std::fs::write(at.0.join("storage/latest"), format!("{latest}\n")).unwrap();
    }
    std::fs::create_dir(at.0.join("dist")).unwrap();
    for file in files {
        std::fs::write(at.0.join("dist").join(file), file).unwrap();
    }
    std::fs::write(at.0.join("answers"), answers.join("\n") + "\n").unwrap();
    let folder = at.0.display().to_string();
    let dist = format!("{folder}/dist");
    let env = [
        ("TAG", "v2.3.0"),
        ("REPO", "o/r"),
        ("GH_TOKEN", TOKEN),
        ("GITHUB_SHA", ONE),
        ("GITHUB_ENV", "/dev/null"),
        ("RUNNER_TEMP", &folder),
        ("DIST", &dist),
        ("REFUSED", refused),
        ("RELEASES_ROOT", "https://storage"),
        ("RELEASES_REGION", "here"),
        ("INDUSTRY_RELEASES_S3_ACCESS_KEY", "made-up"),
        ("INDUSTRY_RELEASES_S3_SECRET_KEY", "made-up"),
        ("PRERELEASE", "false"),
        ("MAKE_LATEST", "true"),
    ];
    let (ended, said) = at.runs(script, &env);
    let sent = std::fs::read_to_string(at.0.join("sent")).unwrap_or_default();
    (ended, said, sent)
}

/// GitHub is asked for the tag's commit before the first file is copied, before
/// `latest` names the tag and before the draft is published. Without an answer that is
/// the run's commit nothing goes on, and the words say what is left.
#[test]
fn a_release_goes_out_only_while_its_tag_names_the_commit_of_the_run() {
    let flow = read("release.yml");
    let release = &flow.jobs[3];
    let (copy, publish) = (release.script(COPY), release.script(PUBLISH));
    let stands =
        |script: &str, answers: &[&str], latest: &str| sends(script, &["one"], "", answers, latest);
    // As the step before left it: `latest` names this tag once the files are copied.
    let run = |script: &str, answers: &[&str]| {
        let latest = if script == publish { "v2.3.0" } else { "" };
        stands(script, answers, latest)
    };

    let (ended, said, sent) = run(&copy, &[ONE, ONE]);
    assert!(ended, "{said}");
    assert_eq!(sent, "put v2.3.0/one\nput latest\n", "{said}");
    let (ended, said, sent) = run(&publish, &[ONE]);
    assert!(ended, "{said}");
    assert!(!sent.contains("target_commitish"), "{sent}");
    let sent: Vec<&str> = sent.lines().collect();
    assert_eq!(
        sent.len(),
        3,
        "a draft, its file and its publishing: {sent:?}"
    );
    // Nobody sees the release before its files are there.
    assert!(sent[0].contains("-X POST") && sent[0].contains(r#""draft": true"#));
    assert!(sent[1].contains("/releases/7/assets?name=one"));
    assert!(sent[2].contains("-X PATCH") && sent[2].contains(r#""draft": false"#));
    assert!(sent[2].contains(r#""make_latest": "true""#), "{}", sent[2]);

    // Another final may have come while the files went up.
    let asks = |l: &&str| l.contains("$RELEASES_ROOT/latest\"");
    let ask = publish.lines().find(asks).unwrap();
    assert!(ask.contains(" --max-time 60 "), "{ask}");
    for (latest, is) in [
        ("v2.4.0", "false"),
        ("v2.10.0", "false"),
        ("v2.2.9", "true"),
    ] {
        let (ended, said, sent) = stands(&publish, &[ONE], latest);
        let last = sent.lines().last().unwrap_or_default();
        assert!(ended && last.contains("-X PATCH"), "{latest}: {said}");
        let names = format!(r#""make_latest": "{is}""#);
        assert!(last.contains(&names), "{latest}: {last}");
    }
    for latest in ["", "v2.4.0-rc.1", "<html>"] {
        let (ended, said, sent) = stands(&publish, &[ONE], latest);
        assert!(!ended && !sent.contains("PATCH"), "{latest}: {sent}");
        assert!(said.contains("cannot read latest"), "{said}");
        let left = "the draft of v2.3.0 stays unpublished: delete it";
        assert!(said.contains(left), "{said}");
    }

    let long = format!("{ONE}1");
    for answer in [TWO, "none", "", "1111111", &long, "no commit"] {
        let named = if answer == TWO { TWO } else { "unknown" };
        let words = format!("the commit of v2.3.0 is {named}, the run is of {ONE}; ");
        let (ended, said, sent) = run(&copy, &[answer, ONE]);
        assert!(!ended && sent.is_empty(), "{answer}: {sent}");
        let left = "this run copied and published nothing; what an earlier run left still stands";
        assert!(said.contains(&format!("{words}{left}")), "{said}");

        let (ended, said, sent) = run(&copy, &[ONE, answer]);
        assert!(!ended && sent == "put v2.3.0/one\n", "{answer}: {sent}");
        let left = "the files of v2.3.0 stand in the storage, latest does not name it";
        assert!(said.contains(&format!("{words}{left}")), "{said}");

        let (ended, said, sent) = run(&publish, &[answer]);
        assert!(!ended && !sent.contains("PATCH"), "{answer}: {sent}");
        assert!(sent.contains("/releases/7/assets?name=one"), "{sent}");
        assert!(
            said.contains("the draft of v2.3.0 stays unpublished"),
            "{said}"
        );
        assert!(said.contains(&words), "{said}");
    }
}

/// Every other file is in the storage before the installer and its signature, whatever
/// it is called: who can download the installer can download what it asks for.
#[test]
fn the_installer_is_copied_after_every_other_file() {
    let copy = read("release.yml").jobs[3].script(COPY);
    let files = [
        "Industry",
        "0",
        "industry-1",
        "instal",
        "instant",
        "install",
        "install.minisig",
        "tehas-industry-1",
        "zz",
    ];
    let (ended, said, sent) = sends(&copy, &files, "", &[ONE, ONE], "");
    assert!(ended, "{said}");
    let sent: Vec<&str> = sent.lines().collect();
    assert_eq!(sent.len(), files.len() + 1, "{sent:?}");
    let end = [
        "put v2.3.0/install",
        "put v2.3.0/install.minisig",
        "put latest",
    ];
    assert_eq!(
        sent[files.len() - 2..],
        end,
        "the installer is not last: {sent:?}"
    );
}

/// A file that the storage does not take ends the step there: no later file goes up,
/// so no installer without its packages, and `latest` stays.
#[test]
fn a_file_that_is_not_copied_ends_the_copying() {
    let copy = read("release.yml").jobs[3].script(COPY);
    let files = [
        "industry-1.tar.gz",
        "industry-1.tar.gz.minisig",
        "industry-1.tar.gz.sha256",
        "tehas-industry-1.tar.gz",
        "tehas-industry-1.tar.gz.minisig",
        "tehas-industry-1.tar.gz.sha256",
        "tehas-industry-2.tar.gz",
        "install",
        "install.minisig",
    ];
    for (at, refused) in files.iter().enumerate() {
        let (ended, said, sent) = sends(&copy, &files, refused, &[ONE, ONE], "");
        let before: String = files[..at]
            .iter()
            .map(|f| format!("put v2.3.0/{f}\n"))
            .collect();
        assert_eq!(sent, before, "{refused} was not taken: {said}");
        assert!(!ended, "{refused} was not taken, and the step ended well");
    }
}

/// The build has no key and no token, and hands over four files by name and
/// four sums, one an output, taken last.
#[test]
fn the_job_that_builds_hands_over_four_packs_and_the_sum_of_each() {
    let flow = read("release.yml");
    let build = &flow.jobs[2];
    assert_eq!(build.says("runs-on"), Some(HOSTED));
    assert_eq!(build.says("if"), None, "the build runs for every tag");
    assert_eq!(build.named(), BUILDS);
    let given = PACKS.map(|(out, ..)| format!("      {out}: ${{{{ steps.sums.outputs.{out} }}}}"));
    assert_eq!(under(&build.lines, "    outputs:"), given);
    let tag = "${{ github.ref_name }}";
    let files = packs(tag);
    let paths = files
        .iter()
        .map(|f| format!("            ${{{{ runner.temp }}}}/dist/{f}"));
    let mut upload: Vec<String> = [
        "        with:",
        "          name: packs",
        "          path: |",
    ]
    .map(str::to_owned)
    .into();
    upload.extend(paths);
    upload.extend(
        [
            "          if-no-files-found: error",
            "          compression-level: 0",
            "          overwrite: true",
            "          retention-days: 7",
        ]
        .map(str::to_owned),
    );
    assert_eq!(
        build.step("the packs go to the job that signs them")[2..],
        upload
    );
    assert_eq!(build.step(SUMS)[1], "        id: sums");

    let release = &flow.jobs[3];
    let names = files.iter().map(|f| format!("        {f}"));
    assert_eq!(
        under(&release.lines, "      PACKS: |-"),
        names.collect::<Vec<_>>()
    );
    let sums = PACKS.iter().zip(&files);
    let sums =
        sums.map(|((out, ..), f)| format!("        ${{{{ needs.build.outputs.{out} }}}}  {f}"));
    assert_eq!(
        under(&release.lines, "      SUMS: |-"),
        sums.collect::<Vec<_>>()
    );
}

/// The gate and the build see the tag's name and nothing else of the run.
/// The steps of the release that hold a key or the token come last, but for the look
/// where the tag stands, which reads with the token.
#[test]
fn a_job_of_a_release_reads_the_values_it_is_known_to_need() {
    let flow = read("release.yml");
    let tag = |e: &String| e == "github.ref_name";
    let folder = |e: &String| e == "runner.temp";
    let given = |e: &String, from: &str| PACKS.iter().any(|(out, ..)| *e == format!("{from}{out}"));
    for job in &flow.jobs {
        let release = job.name == "release";
        let when = job
            .says("if")
            .map(|l| expressions(&[l]))
            .unwrap_or_default();
        let steps = job.steps();
        let own = job.lines.iter().map(String::as_str);
        let own: Vec<&str> = own.take_while(|l| *l != "    steps:").collect();
        let keyed = if release {
            steps.len() - KEYED
        } else {
            steps.len()
        };
        let place = format!("      - name: {PLACE}");
        let (looks, before): (Vec<_>, Vec<_>) = steps[..keyed].iter().partition(|s| s[0] == place);
        for look in looks {
            let known = ["github.actor", "github.token", "github.repository"];
            assert_eq!(expressions(look), known, "{}", job.at);
        }
        let mut plain = own;
        plain.extend(before.into_iter().flatten());
        for e in expressions(&plain) {
            let known = tag(&e)
                || when.contains(&e)
                || (job.name == "build" && (folder(&e) || given(&e, "steps.sums.outputs.")))
                || (release && (folder(&e) || given(&e, "needs.build.outputs.")));
            assert!(known, "{}: a value not known here: {e}", job.at);
        }
        for step in &steps[keyed..] {
            for e in expressions(step) {
                let known = ["github.token", "github.repository"].contains(&e.as_str())
                    || (e.starts_with("secrets.INDUSTRY_") && NAMED.contains(&&e[8..]));
                assert!(known, "{}: a value not known here: {e}", step[0]);
            }
        }
    }
}

/// The job that releases takes the image's own tools and minisign, and runs no
/// program of the repository or of the packs.
#[test]
fn the_job_that_releases_has_these_steps_and_runs_no_program_of_the_repository() {
    let flow = read("release.yml");
    let release = &flow.jobs[3];
    assert_eq!(release.named(), STEPS);
    assert_eq!(
        release.step("the packs, from the job that built them")[2..],
        [
            "        with:",
            "          name: packs",
            "          path: ${{ runner.temp }}/packs",
        ]
    );

    let mut left = None;
    for line in &release.lines {
        let at = line.len() - line.trim_start().len();
        if left.is_some_and(|left| at > left) {
            // A value of several lines stands further in than its name.
            if left.is_some_and(|left| at == left + 2) {
                let name = line.trim_start().split(':').next().unwrap();
                assert!(NAMED.contains(&name), "a name not known here: {line}");
            }
        } else {
            left = line.trim_start().starts_with("env:").then_some(at);
            assert!(
                left.is_none() || line.ends_with("env:"),
                "one a line: {line}"
            );
        }
    }

    let mut reads = Vec::new();
    for line in release.steps().concat() {
        let code = line.trim_start();
        if line.starts_with("          ") {
            for word in PROGRAMS {
                assert!(!code.contains(word), "a program of the repository: {line}");
            }
            let read_in = [". ", "sh ", "$", "\"$"]
                .iter()
                .any(|s| code.starts_with(s))
                || ["; . ", "& . ", "| . ", "(. "]
                    .iter()
                    .any(|s| code.contains(s));
            assert!(!read_in, "a file is read in or run: {line}");
        }
        if ["crates/", "deploy/", "vendor/"]
            .iter()
            .any(|f| code.contains(f))
        {
            reads.push(code);
        }
        for file in ["GITHUB_PATH", "GITHUB_OUTPUT", "GITHUB_STATE"] {
            assert!(!code.contains(file), "{line}");
        }
        if code.contains("GITHUB_ENV") {
            let name = |n: &str| {
                code.starts_with(&format!("echo \"{n}=")) && code.ends_with(r#"" >>"$GITHUB_ENV""#)
            };
            assert!(
                LEFT.iter().any(|n| name(n)),
                "a name not known here: {line}"
            );
        }
    }
    assert_eq!(reads, READS, "what it reads of the repository");
}

/// A run of a step of release.yml by itself, as the runner starts it.
struct Case {
    at: testing::TestDir,
    sums: String,
}

const TAG: &str = "v9.9.9-rc.1";

impl Case {
    /// Four packs as the build leaves them, taken by their sums, which come
    /// from the build's own step.
    fn new(flow: &Workflow) -> Case {
        let at = testing::TestDir::new("workflows-packs");
        let sums = String::new();
        let mut case = Case { at, sums };
        std::fs::create_dir(case.at.join("dist")).unwrap();
        for pack in packs(TAG) {
            std::fs::write(
                case.at.join("dist").join(&pack),
                format!("the bytes of {pack}"),
            )
            .unwrap();
        }
        let (ok, said) = case.run(&flow.jobs[2].script(SUMS));
        assert!(ok, "{said}");
        let given = std::fs::read_to_string(case.at.join("output")).unwrap();
        let given: Vec<(&str, &str)> = given.lines().map(|l| l.split_once('=').unwrap()).collect();
        assert_eq!(
            given.iter().map(|g| g.0).collect::<Vec<_>>(),
            PACKS.map(|p| p.0)
        );
        let line = |(g, f): (&(&str, &str), String)| format!("{}  {f}", g.1);
        case.sums = given
            .iter()
            .zip(packs(TAG))
            .map(line)
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::rename(case.at.join("dist"), case.at.join("packs")).unwrap();
        case
    }

    fn run(&self, script: &str) -> (bool, String) {
        let file = self.at.join("step.sh");
        std::fs::write(&file, script).unwrap();
        let out = Command::new("bash")
            .args(["--noprofile", "--norc", "-eo", "pipefail"])
            .arg(&file)
            .env("TAG", TAG)
            .env("PACKS", packs(TAG).join("\n"))
            .env("SUMS", &self.sums)
            .env("RUNNER_TEMP", &*self.at)
            .env("DIST", self.at.join("dist"))
            .env("GITHUB_OUTPUT", self.at.join("output"))
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (
            out.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    fn pack(&self, folder: &str, at: usize) -> PathBuf {
        self.at.join(folder).join(&packs(TAG)[at])
    }
}

type Fault = (&'static str, fn(&mut Case), &'static str);

#[test]
fn the_release_takes_the_four_packs_of_the_build_and_no_others() {
    let flow = read("release.yml");
    let take = flow.jobs[3].script(TAKE);
    let case = Case::new(&flow);
    let (ok, said) = case.run(&take);
    assert!(ok, "{said}");
    for (at, pack) in packs(TAG).iter().enumerate() {
        let sum = std::fs::read_to_string(case.at.join("dist").join(format!("{pack}.sha256")));
        assert_eq!(sum.unwrap().trim_end(), case.sums.lines().nth(at).unwrap());
    }

    let (names, sum, bytes) = (
        "these are not the four packs",
        "not one sum for each",
        "FAILED",
    );
    let faults: [Fault; 10] = [
        ("a pack is changed", |c| add(&c.pack("packs", 3)), bytes),
        (
            "two packs are swapped",
            |c| {
                std::fs::rename(c.pack("packs", 0), c.at.join("x")).unwrap();
                std::fs::rename(c.pack("packs", 1), c.pack("packs", 0)).unwrap();
                std::fs::rename(c.at.join("x"), c.pack("packs", 1)).unwrap();
            },
            bytes,
        ),
        (
            "a file is too many",
            |c| add(&c.at.join("packs/more.tar.gz")),
            names,
        ),
        (
            "a hidden file is too many",
            |c| add(&c.at.join("packs/.more")),
            names,
        ),
        (
            "a folder is too many",
            |c| std::fs::create_dir(c.at.join("packs/more")).unwrap(),
            names,
        ),
        (
            "a pack is missing",
            |c| std::fs::remove_file(c.pack("packs", 2)).unwrap(),
            names,
        ),
        (
            "a link stands for a pack",
            |c| {
                std::fs::rename(c.pack("packs", 0), c.at.join("x")).unwrap();
                std::os::unix::fs::symlink(c.at.join("x"), c.pack("packs", 0)).unwrap();
            },
            names,
        ),
        ("a sum is empty", |c| c.sums = c.sums[64..].to_owned(), sum),
        ("a sum is short", |c| c.sums = c.sums[1..].to_owned(), sum),
        (
            "a sum has two lines",
            |c| c.sums = format!("{}  more.tar.gz\n{}", &c.sums[..64], c.sums),
            sum,
        ),
    ];
    for (what, fault, words) in faults {
        let mut case = Case::new(&flow);
        fault(&mut case);
        let (ok, said) = case.run(&take);
        assert!(!ok && said.contains(words), "{what}: {said}");
    }
}

/// The signing step looks at the files again before it looks for the key: with
/// none here, nine right files bring it as far as that.
#[test]
fn the_key_comes_after_the_nine_files_are_looked_at_again() {
    let flow = read("release.yml");
    let release = &flow.jobs[3];
    let (take, sign) = (release.script(TAKE), release.script(SIGN));
    let names = "these are not the 9 files";
    let faults: [Fault; 5] = [
        (
            "the nine files",
            |_| (),
            "INDUSTRY_MINISIGN_SECRET_KEY is not set",
        ),
        (
            "a pack is too many",
            |c| add(&c.at.join("dist/tehas-industry-v9.9.8-linux-x86_64.tar.gz")),
            names,
        ),
        (
            "the installer is missing",
            |c| std::fs::remove_file(c.at.join("dist/install")).unwrap(),
            names,
        ),
        (
            "a sum's file is missing",
            |c| {
                let sum = format!("{}.sha256", c.pack("dist", 0).display());
                std::fs::remove_file(sum).unwrap();
            },
            names,
        ),
        ("a pack is changed", |c| add(&c.pack("dist", 0)), "FAILED"),
    ];
    for (what, fault, words) in faults {
        let mut case = Case::new(&flow);
        let (ok, said) = case.run(&take);
        assert!(ok, "{said}");
        add(&case.at.join("dist/install"));
        fault(&mut case);
        let (ok, said) = case.run(&sign);
        assert!(!ok && said.contains(words), "{what}: {said}");
        let key = "is not set";
        assert_eq!(said.contains(key), words.contains(key), "{what}: {said}");
    }
}

/// minisign as the signing step calls it: the signature holds the trusted
/// comment alone. HOOK runs once the last file, the installer, is signed.
const MINISIGN: &str = r#"
INDUSTRY_MINISIGN_SECRET_KEY=key
minisign() {
  local does=$1 file='' comment=''
  while [ $# -gt 0 ]; do
    case $1 in -m) file=$2 ;; -t) comment=$2 ;; esac
    shift
  done
  if [ "$does" = -V ]; then
    echo "Trusted comment: $(cat "$file.minisig")"
    return
  fi
  echo "$comment" >"$file.minisig"
  if [ "${file##*/}" = install ]; then HOOK; fi
}
"#;

#[test]
fn the_signing_leaves_fourteen_files() {
    let flow = read("release.yml");
    let release = &flow.jobs[3];
    let (take, sign) = (release.script(TAKE), release.script(SIGN));
    let names = "these are not the 14 files";
    for (what, hook, words) in [
        ("each file and its signature", "true", "14 files"),
        ("a file is too many", r#"echo x >"$DIST/more""#, names),
        (
            "a signature is gone",
            r#"rm "$DIST"/industry-*-aarch64.tar.gz.minisig"#,
            names,
        ),
        ("another trusted comment", r#"echo x >"$file.minisig""#, ""),
    ] {
        let case = Case::new(&flow);
        let (ok, said) = case.run(&take);
        assert!(ok, "{said}");
        add(&case.at.join("dist/install"));
        let (ok, said) = case.run(&format!("{}{sign}", MINISIGN.replace("HOOK", hook)));
        assert_eq!(ok, hook == "true", "{what}: {said}");
        assert!(said.contains(words), "{what}: {said}");
    }
}

/// curl as the look at what stands calls it: GitHub answers GITHUB, and the
/// storage gives a file of the folder `storage`, or answers STORAGE.
const CURL: &str = r#"
RELEASES_ROOT=https://storage REPO=o/r GH_TOKEN=token
curl() {
  local out='' url=''
  while [ $# -gt 0 ]; do
    case $1 in -o) out=$2 ;; https:*) url=$1 ;; esac
    shift
  done
  case $url in
    "https://api.github.com/"*"/$TAG") cat >/dev/null; printf GITHUB ;;
    "https://storage/$TAG/"*)
      if [ -e "$RUNNER_TEMP/storage/${url##*/}" ]; then
        cp "$RUNNER_TEMP/storage/${url##*/}" "$out"
        printf 200
      else
        printf STORAGE
      fi ;;
    *) echo "asked for $url" >&2; return 1 ;;
  esac
}
"#;

#[test]
fn a_release_that_stands_and_other_bytes_in_the_storage_stop_it() {
    let flow = read("release.yml");
    let look = flow.jobs[3].script(STANDS);
    let same: fn(&Path, &Path) = |from, to| {
        std::fs::copy(from, to).unwrap();
    };
    let other: fn(&Path, &Path) = |_, to| add(to);
    let nothing: fn(&Path, &Path) = |_, _| ();
    for (github, storage, there, words) in [
        ("404", "404", nothing, None),
        ("404", "404", same, None),
        ("404", "404", other, Some("the storage holds another")),
        ("200", "404", nothing, Some("is published already")),
        ("403", "404", nothing, Some("GitHub answered 403")),
        ("404", "403", nothing, Some("the storage answered 403")),
        ("404", "500", nothing, Some("the storage answered 500")),
    ] {
        let case = Case::new(&flow);
        std::fs::rename(case.at.join("packs"), case.at.join("dist")).unwrap();
        std::fs::create_dir(case.at.join("storage")).unwrap();
        there(&case.pack("dist", 3), &case.pack("storage", 3));
        let curl = CURL.replace("GITHUB", github).replace("STORAGE", storage);
        let (ok, said) = case.run(&format!("{curl}{look}"));
        assert_eq!(ok, words.is_none(), "{github}, {storage}: {said}");
        assert!(
            said.contains(words.unwrap_or("")),
            "{github}, {storage}: {said}"
        );
    }
}

/// Adds a byte to a file, and makes the file where there is none.
fn add(file: &Path) {
    let mut bytes = std::fs::read(file).unwrap_or_default();
    bytes.push(b'x');
    std::fs::write(file, bytes).unwrap();
}
