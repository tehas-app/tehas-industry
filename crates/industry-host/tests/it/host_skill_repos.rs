//! Skills from other repositories: the record the host keeps, and whether
//! the settings name more than it has. The fetch laws died with the reader
//! that asked GitHub for the repositories; they come back with the child
//! host over the direct wire.

use std::path::Path;

use industry_host::{installed, pending};
use settings::{InstalledSkillRepo, SkillRepo};

/// A commit, as the pure tests name one.
const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

fn acme(path: Option<&str>) -> SkillRepo {
    SkillRepo {
        repo: "acme/skills".to_owned(),
        git_ref: "v1.0.0".to_owned(),
        path: path.map(str::to_owned),
    }
}

#[test]
fn a_change_of_repository_or_ref_is_pending_and_the_same_is_not() {
    let have = installed(Path::new("/nonexistent"));
    assert!(have.is_empty());
    assert!(!pending(&[], &have));
    assert!(pending(&[acme(None)], &have));
    let have = vec![InstalledSkillRepo {
        repo: "acme/skills".to_owned(),
        commit: COMMIT.to_owned(),
        git_ref: "v1.0.0".to_owned(),
        skills: vec!["deploy".to_owned()],
    }];
    assert!(!pending(&[acme(Some("skills"))], &have));
    let mut moved = acme(None);
    moved.git_ref = "v1.1.0".to_owned();
    assert!(pending(&[moved], &have));
    assert!(pending(&[], &have));
}

/// The record is read from `REPOS` beside the skills; a comment and a line
/// that does not read are passed over, and no file is none.
#[test]
fn installed_reads_the_record_beside_the_skills() {
    let d = testing::TestDir::new("industry-skill-repos-installed");
    std::fs::write(
        d.join("REPOS"),
        format!("# a comment\nacme/skills {COMMIT} v1.0.0 deploy review\nbroken line\n"),
    )
    .unwrap();
    assert_eq!(
        installed(&d),
        vec![InstalledSkillRepo {
            repo: "acme/skills".to_owned(),
            commit: COMMIT.to_owned(),
            git_ref: "v1.0.0".to_owned(),
            skills: vec!["deploy".to_owned(), "review".to_owned()],
        }]
    );
    assert!(installed(&d.join("elsewhere")).is_empty());
}
