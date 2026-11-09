//! `industry bootstrap <user@host>` from a laptop: download the release for
//! the host's architecture with the laptop's own `gh`, check its signature
//! here, copy the programs and the workshop's skills over ssh and run `init`
//! there on this terminal.
//! The host needs no token for it, and no secret is in a command line: the
//! questions and their answers go through the ssh session.

use std::path::Path;

use super::layout::Layout;
use super::release;
use crate::create::Step;

const REMOTE_PRESEED: &str = "/tmp/industry-preseed.toml";
/// The programs of a release.
const PROGRAMS: [&str; 8] = [
    "industry",
    "industry-gateway",
    "industry-workshop",
    "industry-mcp",
    "industry-millwright",
    "industry-concierge",
    "industry-wizard",
    "industry-patrol",
];

/// The download, on the laptop.
pub fn download(tag: &str, arch: &str, dir: &Path) -> Step {
    let mut args = vec![
        "release".to_owned(),
        "download".to_owned(),
        tag.to_owned(),
        "-R".to_owned(),
        release::REPO.to_owned(),
        "-D".to_owned(),
        dir.display().to_string(),
        "--clobber".to_owned(),
    ];
    for f in release::files(tag, arch) {
        args.push("-p".to_owned());
        args.push(f);
    }
    Step::new(&format!("download {tag} for {arch}"), "gh", args)
}

/// After the check: copy, unpack the programs into `/usr/local/bin` and
/// the skills into their own directory, replacing what was there, clean
/// up, and the preseed file when there is one.
pub fn install_steps(
    target: &str,
    tag: &str,
    arch: &str,
    dir: &Path,
    preseed: Option<&Path>,
) -> Vec<Step> {
    let remote = format!("/tmp/industry-{tag}.tar.gz");
    let host = Layout::system();
    let bin = host.bin().display().to_string();
    let skills = host.skills();
    let share = skills.parent().unwrap_or(&skills).display().to_string();
    let skills = skills.display().to_string();
    let ssh = |what: &str, args: &[&str]| {
        let mut a = vec![target.to_owned()];
        a.extend(args.iter().map(|x| (*x).to_owned()));
        Step::new(what, "ssh", a)
    };
    let mut programs = vec!["sudo", "tar", "-xzf", &remote, "-C", &bin];
    programs.extend(PROGRAMS);
    let mut steps = vec![
        Step::new(
            "copy the release",
            "scp",
            vec![
                "-q".to_owned(),
                dir.join(release::tarball(tag, arch)).display().to_string(),
                format!("{target}:{remote}"),
            ],
        ),
        ssh("install the programs", &programs),
        ssh(
            "a directory for the skills",
            &["sudo", "install", "-d", "-m", "0755", &share],
        ),
        // Replaced, not merged, so a skill or file the release dropped does
        // not stay.
        ssh("clear the skills", &["sudo", "rm", "-rf", &skills]),
        ssh(
            "install the skills",
            &["sudo", "tar", "-xzf", &remote, "-C", &share, "skills"],
        ),
        ssh("remove the copy", &["rm", "-f", &remote]),
    ];
    if let Some(p) = preseed {
        steps.push(Step::new(
            "copy the preseed",
            "scp",
            vec![
                "-q".to_owned(),
                p.display().to_string(),
                format!("{target}:{REMOTE_PRESEED}"),
            ],
        ));
    }
    steps
}

/// `ssh`'s arguments for `init` on the host, with a terminal, so it asks
/// here.
pub fn init_command(target: &str, preseed: Option<&str>) -> Vec<String> {
    let mut a = ["-t", target, "sudo", "/usr/local/bin/industry", "init"]
        .map(str::to_owned)
        .to_vec();
    if let Some(p) = preseed {
        a.push("--preseed".to_owned());
        a.push(p.to_owned());
    }
    a
}

/// Where `install_steps` puts the preseed on the host.
pub fn remote_preseed() -> &'static str {
    REMOTE_PRESEED
}
