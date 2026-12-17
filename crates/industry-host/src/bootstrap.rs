//! `industry bootstrap <user@host>` from a laptop: download the release for
//! the host's architecture, with no credential, check its
//! signature here, copy the programs and the workshop's skills over ssh and
//! run `init` there on this terminal.
//! The host needs no token for it, and no secret is in a command line: the
//! questions and their answers go through the ssh session.

use std::path::Path;

use super::release;
use provision::create::{Runner, Step};
use provision::layout::Layout;

const REMOTE_PRESEED: &str = "/tmp/industry-preseed.toml";

/// The download, on the laptop: the release's tarball, hash and signature
/// into `dir`, from where industry's releases are published for anyone,
/// with no credential (tehas-industry#1824), and the tarball checked
/// against its hash ([`release::sum_holds`]).
pub fn download<R: Runner>(r: &R, tag: &str, arch: &str, dir: &Path) -> Result<(), String> {
    provision::layout::download(r, tag, &provision::layout::files(tag, arch), dir)
        .and_then(|()| release::sum_holds(dir, tag, arch))
        .map_err(|e| format!("download {tag} for {arch}: {e}"))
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
) -> Result<Vec<Step>, String> {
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
    // Named one by one: a bare tar would unpack the laptop's program too.
    programs.extend(release::host_programs()?);
    // The adapter's files travel as one uncompressed tar of their own,
    // kept where the programs are; the release carries none for a machine
    // of another kind.
    if arch == "x86_64" {
        programs.push(super::adapter::ADAPTER_FILES);
    }
    let mut steps = vec![
        Step::new(
            "copy the release",
            "scp",
            vec![
                "-q".to_owned(),
                dir.join(provision::layout::tarball(tag, arch))
                    .display()
                    .to_string(),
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
    Ok(steps)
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
