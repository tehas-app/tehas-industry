//! What a host is told whose workshop is not handed its sockets: this release's
//! workshop answers nobody without them, and 2.3 is the release that hands them.

use std::path::Path;

use provision::create::Runner;
use provision::layout::Layout;
use service_containers::workshop::{CONTAINER, Handed, handed};
use settings::Settings;

use super::HostRunner;
use super::upgrade;

/// The newest release of the line 2.3 that this one holds: the first of them in
/// `CHANGELOG.md`, read by `build.rs`. A patch of 2.3 is merged with its entry,
/// so nobody has to write the tag here.
pub const LAST_2_3: &str = env!("INDUSTRY_LAST_2_3");

/// The first release whose `workshop create` hands the workshop its sockets.
const HANDS_OVER_SINCE: &str = "v2.3.0";

/// Why an upgrade to this release stops before it changes anything, asked by
/// the settings check where `exe`, the program running, is the one the upgrade
/// unpacked. The sockets come first: the question on nftables has the container
/// fetch a package.
pub fn workshop_refused<R: Runner>(r: &R, l: &Layout, s: &Settings, exe: &Path) -> Option<String> {
    if s.workshop.is_none() || !upgrade::is_unpacked(l, exe) {
        return None;
    }
    unhandled(r, r, l, "Nothing was changed", "run the upgrade again")
        .or_else(|| upgrade::fence_refused(r, l, s, exe))
}

/// Why `init` writes no names for Caddy: they are those of a workshop that is
/// handed its sockets. Asked in the project of the settings, where it is not
/// that of `r`.
pub(crate) fn names_refused<R: HostRunner>(r: &R, l: &Layout, s: &Settings) -> Option<String> {
    s.workshop.as_ref()?;
    let (kept, again) = (
        "Caddy's names were not written",
        "run sudo industry init again",
    );
    match r.on_project_of(s) {
        Some(there) => unhandled(r, &there, l, kept, again),
        None => unhandled(r, r, l, kept, again),
    }
}

/// Why this release cannot go by the workshop's sockets on the host of `r`, whose
/// containers `there` reaches in the project they are in, what was
/// `kept` from change, and what a person does before they do it `again`, on one
/// line. None where the workshop has them, and where it has no container yet.
fn unhandled<H: Runner, R: Runner>(
    r: &H,
    there: &R,
    l: &Layout,
    kept: &str,
    again: &str,
) -> Option<String> {
    let project = there.project().map(|p| format!(" --project {p}"));
    let project = project.unwrap_or_default();
    let (why, way) = match handed(there) {
        Handed::Yes | Handed::NotThere => return None,
        Handed::Stopped => (
            "its container is stopped, so it cannot be asked whether it is handed its sockets"
                .to_owned(),
            format!("start it with sudo incus{project} start {CONTAINER}"),
        ),
        Handed::NoAnswer(why) => (
            format!("its container does not say whether it is handed its sockets: {why}"),
            format!("see with sudo incus{project} list {CONTAINER} that it runs"),
        ),
        Handed::No => {
            let not = "it is not handed its sockets, without which this release answers nobody";
            match in_place(r, l) {
                Ok(way) => (not.to_owned(), format!("run {way}")),
                Err(why) => (
                    format!("{not}, and the release in place cannot be read: {why}"),
                    format!(
                        "see that {} version prints a release",
                        l.bin().join("industry").display()
                    ),
                ),
            }
        }
    };
    let line = format!("the workshop: {why}. {kept}: first {way}, then {again}");
    Some(line.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The command that hands the workshop its sockets on this host, by the release
/// that its `industry` says it is of. One before 2.3 goes to the newest 2.3
/// first, whose own `create` does it.
fn in_place<R: Runner>(r: &R, l: &Layout) -> Result<String, String> {
    let industry = l.bin().join("industry").display().to_string();
    let out = r
        .ask(&industry, &["version".to_owned()])
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(out.failure());
    }
    let is = upgrade::version(String::from_utf8_lossy(&out.stdout).trim())?;
    let before = is < upgrade::version(HANDS_OVER_SINCE)? && is < upgrade::version(LAST_2_3)?;
    Ok(match before {
        true => format!("sudo industry upgrade --version {LAST_2_3}"),
        false => "sudo industry workshop create".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tag a person is sent to is the newest 2.3 of the changelog, wherever
    /// its entry stands there.
    #[test]
    fn the_release_on_the_way_is_the_newest_2_3_of_the_changelog() {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHANGELOG.md");
        let text = std::fs::read_to_string(at).unwrap();
        let tags = text.lines().filter_map(|l| l.strip_prefix("## v2.3."));
        let tags = tags.map(|l| format!("v2.3.{}", l.split(' ').next().unwrap()));
        let newest = tags.map(|t| upgrade::version(&t).unwrap()).max().unwrap();
        assert_eq!(upgrade::version(LAST_2_3), Ok(newest));
        assert!(LAST_2_3.starts_with('v'), "{LAST_2_3}");
    }
}
