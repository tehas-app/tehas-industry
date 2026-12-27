//! Node in CI: every job that runs the gate installs the pinned node before
//! it, checked against its sha256 and its version, and puts it on the PATH,
//! since under CI a node that is missing fails the page scripts' Node tests.

use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const NODE: &str = "- name: node at the pinned version";

fn workflow(name: &str) -> String {
    std::fs::read_to_string(workspace_root().join(".github/workflows").join(name)).unwrap()
}

// The node step's lines, trimmed, and whether it comes before the gate.
fn node_step(name: &str, gate: &str) -> Vec<String> {
    let text = workflow(name);
    let at = text
        .find(NODE)
        .unwrap_or_else(|| panic!("{name} installs node"));
    let gate_at = text
        .find(&format!("- name: {gate}\n"))
        .unwrap_or_else(|| panic!("{name} runs the gate"));
    assert!(at < gate_at, "{name} installs node before the gate");
    let rest = &text[at + NODE.len()..];
    let end = rest.find("- name: ").unwrap_or(rest.len());
    rest[..end].lines().map(|l| l.trim().to_owned()).collect()
}

// A `KEY=value` line of the vendored tehas host/versions.env.
fn pinned(key: &str) -> String {
    let path = workspace_root().join("vendor/tehas/host/versions.env");
    let text = std::fs::read_to_string(&path).unwrap();
    text.lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("{} names {key}", path.display()))
        .trim()
        .to_owned()
}

fn value<'a>(step: &'a [String], key: &str) -> &'a str {
    step.iter()
        .find_map(|l| l.strip_prefix(&format!("{key}: ")))
        .unwrap_or_else(|| panic!("the step names {key}"))
}

#[test]
fn every_gate_runs_with_the_pinned_node() {
    let verify = node_step("verify.yml", "scripts/verify.sh");
    let release = node_step("release.yml", "the gate");
    assert_eq!(verify, release, "both jobs install node the same way");

    let version = value(&verify, "NODE_VERSION");
    assert!(
        version.split('.').count() == 3 && version.split('.').all(|p| p.parse::<u32>().is_ok()),
        "a version in full: {version}"
    );
    let sha = value(&verify, "NODE_SHA256");
    assert!(
        sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "a sha256: {sha}"
    );
    assert_eq!(
        version,
        pinned("NODE_VERSION"),
        "the version tehas pins in vendor/tehas/host/versions.env"
    );
    assert_eq!(
        sha,
        pinned("NODE_SHA256"),
        "the sha256 tehas pins in vendor/tehas/host/versions.env"
    );

    let pos = |line: &str| {
        verify
            .iter()
            .position(|l| l == line)
            .unwrap_or_else(|| panic!("the step runs {line}"))
    };
    let check = pos(r#"echo "$NODE_SHA256  $new/node.tar.xz" | sha256sum -c -"#);
    let unpack = pos(r#"tar -xJf "$new/node.tar.xz" -C "$new" --strip-components=1"#);
    assert!(
        check < unpack,
        "the archive is checked before it is unpacked"
    );
    let tried = pos(r#"test "$("$new/bin/node" --version)" = "v$NODE_VERSION""#);
    let placed = pos(r#"mv -T "$new" "$dir""#);
    assert!(
        unpack < tried && tried < placed,
        "a node is unpacked in a folder of its own and run before it is moved into the cache"
    );
    assert!(
        verify
            .iter()
            .any(|l| l == r#"new=$(mktemp -d "$root/.new.XXXXXX")"#),
        "each run unpacks in a folder of its own beside the cache"
    );
    assert!(
        !verify.iter().any(|l| l.contains(r#"-C "$dir""#)),
        "nothing is unpacked straight into the cache"
    );
    assert!(
        verify
            .iter()
            .any(|l| l == r#"if [ "$("$bin" --version 2>/dev/null)" != "v$NODE_VERSION" ]; then"#),
        "a cached node that does not run at the version is replaced"
    );
    let runs = pos(r#"test "$("$bin" --version)" = "v$NODE_VERSION""#);
    let path = pos(r#"echo "$dir/bin" >> "$GITHUB_PATH""#);
    assert!(runs < path, "a node that will not run fails the step");
    assert!(
        verify
            .iter()
            .any(|l| l == "root=$HOME/.cache/tehas-industry-node")
            && verify.iter().any(|l| l == "dir=$root/$NODE_VERSION"),
        "kept between runs by its version"
    );
    for line in &verify {
        assert!(
            !line.starts_with("continue-on-error:") && !line.starts_with("if:"),
            "the node step runs on every run and its failure fails the job: {line}"
        );
        assert!(
            !line.contains("set +e") && !line.contains("|| true"),
            "the node step stops at the first command that fails: {line}"
        );
    }
}
