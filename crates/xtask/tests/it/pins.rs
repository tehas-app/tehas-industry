//! `cargo xtask pins` as it is run: a small checkout, and beside it the
//! repositories it pins, made here. A git settings file of the test's own
//! sends their addresses to those folders, so nothing reaches the network.

use std::path::Path;
use std::process::{Command, Output};

use testing::TestDir;
use xtask::root;

/// The sum the checkout's component has.
const SUM: &str = "5e";

const COMPONENT: &str = "tree/vendor/tehas/api/adapter/component.pin";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// The checkout, its repositories and the home with the settings file.
struct World(TestDir);

impl World {
    /// Each repository has `v2.2.0` and, on it, `v2.3.0-alpha.1`, which the
    /// checkout pins.
    fn new() -> World {
        let world = World(TestDir::new("xtask-pins-world"));
        for name in ["factory", "plugin", "crates"] {
            let repo = world.0.join(name);
            std::fs::create_dir_all(&repo).unwrap();
            git(&repo, &["init", "-q", "-b", "main"]);
            git(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]);
            git(&repo, &["tag", "v2.2.0"]);
            git(&repo, &["commit", "-q", "--allow-empty", "-m", "newer"]);
            git(&repo, &["tag", "v2.3.0-alpha.1"]);
        }
        let mut lines = String::new();
        for (name, address) in [
            ("factory", xtask::repo_url(settings::RELEASE_REPO_DEFAULT)),
            ("plugin", xtask::repo_url("acme/plugin")),
            ("crates", "https://example.test/crates".to_owned()),
        ] {
            let at = world.0.join(name);
            lines += &format!("[url \"{}\"]\n\tinsteadOf = {address}\n", at.display());
        }
        world.write("home/.gitconfig", &lines);
        world.pin("v2.3.0-alpha.1");
        world
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// The checkout's pins, all at `tag`.
    fn pin(&self, tag: &str) {
        let at = |name: &str| {
            let rev = format!("{tag}^{{commit}}");
            git(&self.0.join(name), &["rev-parse", &rev])
        };
        let tarball = provision::layout::tehas_tarball(tag);
        let commit = at("factory");
        self.write(
            "tree/vendor/tehas/MANIFEST",
            &format!("tag {tag}\ncommit {commit}\nrelease {tarball} ab\n"),
        );
        // This tree's own two pins, moved to the tag.
        for file in [xtask::ADAPTER_PIN, xtask::FRONT_PIN] {
            let text = std::fs::read_to_string(root().join(file)).unwrap();
            let own = text.lines().find_map(|l| l.strip_prefix("tag ")).unwrap();
            self.write(&format!("tree/{file}"), &text.replace(own, tag));
        }
        let plugin = at("plugin");
        self.write(
            COMPONENT,
            &format!("tag={tag}\ncommit={plugin}\ncomponent-sha256={SUM}\n"),
        );
        let entry = serde_json::json!({
            "repo": "acme/plugin",
            "commit": plugin,
            "version": tag.trim_start_matches('v'),
            "wasm": {"a.wasm": {"sha256": SUM}},
        });
        self.write(
            "tree/vendor/tehas/api/plugins-default",
            &serde_json::json!({"entries": [{"entry": entry}]}).to_string(),
        );
        let crates = at("crates");
        self.write(
            "tree/Cargo.lock",
            &format!("source = \"git+https://example.test/crates?tag={tag}#{crates}\"\n"),
        );
    }

    /// A patch `v2.2.1` of the repository `name`, which `v2.3.0-alpha.1`
    /// does not have.
    fn patch(&self, name: &str) {
        let repo = self.0.join(name);
        git(&repo, &["checkout", "-q", "-b", "older", "v2.2.0"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "patch"]);
        git(&repo, &["tag", "v2.2.1"]);
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command
            .arg("pins")
            .arg(self.0.join("tree"))
            .env("HOME", self.0.join("home"))
            .env_remove("XDG_CONFIG_HOME")
            .env("CARGO_TARGET_DIR", self.0.join("target"));
        command
    }

    /// The command's exit status and what it said.
    fn run(&self) -> (Option<i32>, String) {
        ended(&self.command().output().unwrap())
    }
}

fn ended(out: &Output) -> (Option<i32>, String) {
    let said = [&out.stdout[..], &out.stderr[..]].concat();
    (out.status.code(), String::from_utf8(said).unwrap())
}

#[test]
fn the_command_ends_with_0_where_every_pin_holds_and_with_1_where_one_does_not() {
    let (code, said) = World::new().run();
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(said.lines().count(), 3, "{said}");
    assert!(said.lines().all(|l| l.ends_with("holds v2.2.0")), "{said}");

    // Whichever of the three lacks its patch, the command fails.
    for name in ["factory", "plugin", "crates"] {
        let world = World::new();
        world.patch(name);
        let (code, said) = world.run();
        assert_eq!(code, Some(1), "{name}: {said}");
        assert!(said.contains("does not hold v2.2.1"), "{name}: {said}");
    }
}

#[test]
fn a_pin_file_that_is_not_known_fails() {
    for file in ["vendor/probe.pin", "vendor/tehas/api/deep/probe.pin"] {
        let world = World::new();
        world.write(&format!("tree/{file}"), "tag v2.3.0-alpha.1\n");
        let (code, said) = world.run();
        assert_eq!(code, Some(1), "{file}: {said}");
        let unknown = format!("{file}: a pin file this check does not know");
        assert!(said.contains(&unknown), "{said}");
    }
}

/// The component's own pin is asked, also where the list names another tag.
#[test]
fn the_component_s_pin_is_asked_by_itself() {
    let world = World::new();
    let first = git(&world.0.join("plugin"), &["rev-parse", "v2.2.0^{commit}"]);
    let pin = format!("tag=v2.2.0\ncommit={first}\ncomponent-sha256={SUM}\n");
    world.write(COMPONENT, &pin);
    world.patch("plugin");
    let (code, said) = world.run();
    assert_eq!(code, Some(1), "{said}");
    let own = |l: &str| l.contains("component.pin: ") && l.contains("v2.2.0 does not hold v2.2.1");
    assert!(said.lines().any(own), "{said}");

    // A component that no plugin of the list has is no pass.
    world.write(COMPONENT, &pin.replace(SUM, "77"));
    let (code, said) = world.run();
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("no plugin of"), "{said}");
}

/// A caller that stands in a repository of its own, as a git hook does,
/// gets nothing written there.
#[test]
fn the_caller_s_own_repository_gets_no_tag() {
    let world = World::new();
    let own = world.0.join("own");
    std::fs::create_dir_all(&own).unwrap();
    git(&own, &["init", "-q"]);
    let mut command = world.command();
    let (code, said) = ended(&command.env("GIT_DIR", own.join(".git")).output().unwrap());
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(git(&own, &["tag"]), "");
}
