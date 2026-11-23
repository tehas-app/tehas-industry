//! What industry-host writes from the settings: the record of the skills
//! `industry upgrade` installed from other repositories (`[[skills]]`).
//!
//! The rest of what industry-host reads stays at the crate's root, each
//! read for another reason: the record's name and its reader
//! ([`SKILL_REPOS_FILE`](crate::SKILL_REPOS_FILE),
//! [`installed_skill_repos`](crate::installed_skill_repos)),
//! which other crates read, and the checks it makes of each line
//! (`is_commit`, `is_skill_name`); what the loader reads (`is_commit`,
//! `RELEASE_REPO_DEFAULT`) and the type of a loaded field (`SkillRepo`);
//! the secrets' names the surface generator reads in lib.rs
//! (`DEPLOY_TOKEN`, `GATEWAY_KEY_PREFIX`); and the upgrade's rewrite, which
//! `rewritten_copy` runs for xtask, industry and provision too.

use crate::InstalledSkillRepo;

/// [`SKILL_REPOS_FILE`](crate::SKILL_REPOS_FILE)'s text for `repos`.
pub fn skill_repos_text(repos: &[InstalledSkillRepo]) -> String {
    let mut t = String::from(
        "# The skills from other repositories, written by industry upgrade:\n# <repo> <commit> <ref> <skill>...\n",
    );
    for r in repos {
        t.push_str(&r.repo);
        t.push(' ');
        t.push_str(&r.commit);
        t.push(' ');
        t.push_str(&r.git_ref);
        for s in &r.skills {
            t.push(' ');
            t.push_str(s);
        }
        t.push('\n');
    }
    t
}
