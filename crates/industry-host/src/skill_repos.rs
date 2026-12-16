//! Skills from other repositories (spec `2026-11-05-skills-repos.md`). The
//! fetch that read them over GitHub on the machine that runs the install is
//! cut: the reads come back as a child host over the direct wire. What
//! stands is the host's own record: what it has in place, and whether the
//! settings name more than that.

use std::path::Path;

use settings::{InstalledSkillRepo, SKILL_REPOS_FILE, SkillRepo};

/// The repositories the host has in place, from [`SKILL_REPOS_FILE`] beside
/// `skills`; none when the file is not there.
pub fn installed(skills: &Path) -> Vec<InstalledSkillRepo> {
    std::fs::read_to_string(skills.join(SKILL_REPOS_FILE))
        .map(|t| settings::installed_skill_repos(&t))
        .unwrap_or_default()
}

/// Whether the settings name other repositories, or other refs, than the
/// host has in place: the next upgrade has skills to put in place even
/// when its release is the one there.
pub fn pending(wanted: &[SkillRepo], have: &[InstalledSkillRepo]) -> bool {
    wanted.len() != have.len()
        || wanted
            .iter()
            .zip(have)
            .any(|(w, h)| w.repo != h.repo || w.git_ref != h.git_ref)
}
