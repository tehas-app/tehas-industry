//! `industry workshop create` under its old names, from the command line:
//! refused before it reads the settings or the secrets.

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

#[test]
fn foreman_create_is_refused_with_the_new_name() {
    let w = World::new();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["foreman", "create", "--repo"])
        .arg(&w.repo)
        .arg("--secrets")
        .arg(&w.secrets)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(
        err.contains("foreman is the workshop's old name and is no longer known"),
        "{err}"
    );
    assert!(err.contains("sudo industry workshop create"), "{err}");
}

#[test]
fn chat_create_is_refused_with_the_way_on() {
    let w = World::new();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["chat", "create", "--repo"])
        .arg(&w.repo)
        .arg("--secrets")
        .arg(&w.secrets)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("chat create is the chat era's name"), "{err}");
    assert!(err.contains("upgrade to v0.13.1 first"), "{err}");
    assert!(err.contains("From the chat to foreman"), "{err}");
}

/// main.rs reads the host's record of the skills repositories,
/// `host::skill_repos::installed`, and gives it to the workshop's container:
/// service-containers reads no host record of its own (I7 step 13), so a
/// create without it would install no skill from another repository.
#[test]
fn main_gives_the_workshop_the_hosts_skills_record() {
    let main = include_str!("../../src/main.rs");
    let at = main
        .find("fn workshop_create(")
        .expect("main.rs has workshop_create");
    let end = at + 1 + main[at + 1..].find("\nfn ").unwrap();
    let body = &main[at..end];
    let read = body
        .find("industry::host::skill_repos::installed(skills)")
        .expect("workshop_create reads the host's skills record");
    let given = body
        .find("installed: &installed")
        .expect("the record is given as workshop::Skills::installed");
    let create = body
        .find("service_containers::workshop::create(")
        .expect("workshop_create calls the container's create");
    assert!(read < given && given < create, "{body}");
}
