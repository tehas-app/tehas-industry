//! `industry bootstrap <user@host>` from a laptop: download the release for
//! the host's architecture with the laptop's own `gh`, check its signature
//! here, copy the programs over ssh and run `init` there on this terminal.
//! The host needs no token for it, and no secret is in a command line: the
//! questions and their answers go through the ssh session.

use std::path::Path;

use super::release;
use crate::create::Step;

const REMOTE_PRESEED: &str = "/tmp/industry-preseed.toml";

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

/// After the check: copy, unpack into `/usr/local/bin`, clean up, and the
/// preseed file when there is one.
pub fn install_steps(
    target: &str,
    tag: &str,
    arch: &str,
    dir: &Path,
    preseed: Option<&Path>,
) -> Vec<Step> {
    let remote = format!("/tmp/industry-{tag}.tar.gz");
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
        Step::new(
            "install the programs",
            "ssh",
            [
                target,
                "sudo",
                "tar",
                "-xzf",
                &remote,
                "-C",
                "/usr/local/bin",
                "industry",
                "industry-gateway",
            ]
            .map(str::to_owned)
            .to_vec(),
        ),
        Step::new(
            "remove the copy",
            "ssh",
            [target, "rm", "-f", &remote].map(str::to_owned).to_vec(),
        ),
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
