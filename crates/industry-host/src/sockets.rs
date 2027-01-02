//! What a host is told whose workshop is not handed its sockets: this release's
//! workshop answers nobody without them, and 2.3 is the release that hands them.

use std::path::Path;
use std::time::{Duration, Instant};

use provision::create::Runner;
use provision::layout::Layout;
use service_containers::NFTABLES_BOUND;
use service_containers::workshop::{CONTAINER, Handed, handed};
use settings::Settings;

use super::upgrade;

/// The newest release of the line 2.3 that this one holds: the first of them in
/// `CHANGELOG.md`, read by `build.rs`. A patch of 2.3 is merged with its entry,
/// so nobody has to write the tag here.
pub const LAST_2_3: &str = env!("INDUSTRY_LAST_2_3");

/// The first release that goes on to 2.3 by itself, and where one before it reads
/// how it gets to the last patch of 2.2, which comes first (deploy/README.md,
/// "Upgrading industry").
const BY_ITSELF_SINCE: &str = "v2.2.0";
const TO_2_2_3: &str = "take this host, which runs a release before 2.2, to v2.2.3 by the first \
    step and the next ones of \"From an older release\" on \
    https://github.com/tehas-app/tehas-industry/releases/tag/v2.2.3";

/// The first release whose `workshop create` hands the workshop its sockets.
const HANDS_OVER_SINCE: &str = "v2.3.0";

/// Why an upgrade to this release stops before it changes anything, asked by
/// the settings check where `exe`, the program running, is the one the upgrade
/// unpacked. `workshop create` names no Incus project, so the workshop is where
/// `client` looks, which names none either. One may have been made while root's
/// client pointed at the project of the settings, which `r` names: where there is
/// one, it is asked too, and a workshop without its sockets in either place stops
/// the upgrade. So does one that cannot have nftables. The sockets come first:
/// the question on nftables has the container fetch a package. Asked in both
/// places, which may be one, it has the time of one question.
pub fn workshop_refused<C: Runner, R: Runner>(
    client: &C,
    r: &R,
    l: &Layout,
    s: &Settings,
    exe: &Path,
) -> Option<String> {
    if s.workshop.is_none() || !upgrade::is_unpacked(l, exe) {
        return None;
    }
    let refused = |is, project| {
        let is = match is {
            // Nobody is answered there today either, and the `create` that did
            // not end may be one that this release mends.
            Handed::HalfMade => Handed::NotThere,
            is => is,
        };
        let (kept, again) = ("Nothing was changed", "run the upgrade again");
        unhandled(is, client, project, l, kept, again)
    };
    refused(handed(client), None)
        .or_else(|| r.project().and_then(|p| refused(handed(r), Some(p))))
        .or_else(|| {
            let start = Instant::now();
            upgrade::fence_refused(client, l, s, exe, NFTABLES_BOUND).or_else(|| {
                r.project()?;
                upgrade::fence_refused(r, l, s, exe, left(start.elapsed())?)
            })
        })
}

/// What is left of the time for the questions on nftables once the first took
/// `spent`; None where no second is.
fn left(spent: Duration) -> Option<Duration> {
    let left = NFTABLES_BOUND.saturating_sub(spent);
    (left >= Duration::from_secs(1)).then_some(left)
}

/// Why `init` writes no names for Caddy: they are those of a workshop that is
/// handed its sockets. `r` is `init`'s own, which names no Incus project, as
/// that of `workshop create` names none.
pub(crate) fn names_refused<R: Runner>(r: &R, l: &Layout, s: &Settings) -> Option<String> {
    s.workshop.as_ref()?;
    let kept = "Caddy's names were not written";
    unhandled(handed(r), r, None, l, kept, "run sudo industry init again")
}

/// Why this release cannot go by the workshop's sockets, by what [`handed`] says
/// (`is`), on the host of `r`; what was `kept` from change, and what a person
/// does before they do it `again`, on one line. None where the workshop has them,
/// and where it has no container yet. `project` is the Incus project the
/// workshop is in, where that is not the one root's client has selected: no
/// command that brings the workshop its sockets reaches it before a switch.
fn unhandled<R: Runner>(
    is: Handed,
    r: &R,
    project: Option<&str>,
    l: &Layout,
    kept: &str,
    again: &str,
) -> Option<String> {
    let switch = project.map(|p| format!("run sudo incus project switch {p}, then "));
    let switch = switch.unwrap_or_default();
    let project = project
        .map(|p| format!(" --project {p}"))
        .unwrap_or_default();
    let (why, way) = match is {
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
        Handed::No | Handed::HalfMade => {
            let not = "it is not handed its sockets, without which this release answers nobody";
            match in_place(r, l) {
                Ok(way) => (not.to_owned(), format!("{switch}{way}")),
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

/// What a person does first for a workshop with its sockets on this host, by the
/// release that its `industry` says it is of. One of 2.2 goes to the newest 2.3,
/// whose own `create` hands them over, and one before 2.2 has another way.
fn in_place<R: Runner>(r: &R, l: &Layout) -> Result<String, String> {
    let industry = l.bin().join("industry").display().to_string();
    let out = r
        .ask(&industry, &["version".to_owned()])
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(out.failure());
    }
    let is = upgrade::version(String::from_utf8_lossy(&out.stdout).trim())?;
    if is < upgrade::version(BY_ITSELF_SINCE)? {
        return Ok(TO_2_2_3.to_owned());
    }
    let before = is < upgrade::version(HANDS_OVER_SINCE)? && is < upgrade::version(LAST_2_3)?;
    Ok(match before {
        true => format!("run sudo industry upgrade --version {LAST_2_3}"),
        false => "run sudo industry workshop create".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_question_on_nftables_has_what_the_first_left() {
        let of = |ms| left(Duration::from_millis(ms)).map(|d| d.as_millis());
        assert_eq!(of(0), Some(12_000));
        assert_eq!(of(11_000), Some(1000));
        for spent in [11_001, 12_000, 13_000] {
            assert_eq!(of(spent), None, "{spent}");
        }
    }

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
