//! `industry workshop create` from the command line: its old names are
//! unknown, and main.rs hands it the host's skills record.

use std::path::PathBuf;

/// A settings directory and a secrets directory; neither is read.
struct World {
    _dir: testing::TestDir,
    repo: PathBuf,
    secrets: PathBuf,
}

impl World {
    fn new() -> World {
        let dir = testing::TestDir::new("industry-workshop-cli");
        let repo = dir.join("repo");
        let secrets = dir.join("secrets");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        World {
            _dir: dir,
            repo,
            secrets,
        }
    }
}

/// The workshop's names before the renames are no commands: each falls
/// to the usage, as any unknown command does.
#[test]
fn foreman_and_chat_create_are_unknown_commands() {
    let w = World::new();
    for old in ["foreman", "chat"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args([old, "create", "--repo"])
            .arg(&w.repo)
            .arg("--secrets")
            .arg(&w.secrets)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(64), "{old}: {err}");
        assert!(!err.contains("old name"), "{old}: {err}");
    }
}

/// The concierge's commands went with it in 2.0: each falls to the usage,
/// as any unknown command does.
#[test]
fn the_concierges_commands_are_unknown_commands() {
    let w = World::new();
    let with_repo = |verb: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["concierge", verb, "--repo"])
            .arg(&w.repo)
            .arg("--secrets")
            .arg(&w.secrets)
            .output()
            .unwrap()
    };
    let bare = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(args)
            .output()
            .unwrap()
    };
    for out in [
        with_repo("create"),
        bare(&["concierge", "status"]),
        bare(&["concierge"]),
    ] {
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(64), "{err}");
        assert!(err.contains("usage"), "{err}");
    }
}

/// main.rs reads the host's record of the skills repositories,
/// `industry_host::installed`, and gives it to the workshop's container:
/// service-containers reads no host record of its own (I7 step 13), so a
/// create without it would install no skill from another repository.
#[test]
fn main_gives_the_workshop_the_hosts_skills_record() {
    let main = include_str!("../../src/main.rs");
    let at = main
        .find("fn workshop_create<")
        .expect("main.rs has workshop_create");
    let end = at + 1 + main[at + 1..].find("\nfn ").unwrap();
    let body = &main[at..end];
    let read = body
        .find("industry_host::installed(skills)")
        .expect("workshop_create reads the host's skills record");
    let given = body
        .find("installed: &installed")
        .expect("the record is given as workshop::Skills::installed");
    let create = body
        .find("service_containers::workshop::create(")
        .expect("workshop_create calls the container's create");
    assert!(read < given && given < create, "{body}");
}

/// What an upgrade asks of the release it puts in place: the file that its
/// `workshop create` locks. Anybody may ask, and nothing is read or touched.
#[test]
fn the_release_names_the_lock_of_its_create() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["workshop", "lock"])
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(out.status.success());
    let l = provision::layout::Layout::system();
    let at = service_containers::workshop::lock_file(&l);
    let said = String::from_utf8(out.stdout).unwrap();
    assert_eq!(said, format!("{}\n", at.display()));
    assert_eq!(said, "/run/industry-workshop.lock\n");
}
