//! `industry bootstrap <user@host>` from a laptop: download the release for
//! the host's architecture with the laptop's own `gh` sign-in, check its
//! signature here, copy the programs and the workshop's skills over ssh and
//! run `init` there on this terminal.
//! The host needs no token for it, and no secret is in a command line: the
//! questions and their answers go through the ssh session.

use std::path::Path;

use super::layout::Layout;
use super::release;
use crate::create::{Runner, Step};
use crate::github;

const REMOTE_PRESEED: &str = "/tmp/industry-preseed.toml";

/// The download, on the laptop: the release's tarball, hash and signature
/// into `dir`, through `github-client` with the token the laptop's `gh` is
/// signed in with, or as a stranger when it has none, which a public
/// release answers. The token goes in a request's header alone.
pub fn download<R: Runner>(r: &R, tag: &str, arch: &str, dir: &Path) -> Result<(), String> {
    let token = github::ambient_token(r);
    github::download_release(
        r,
        release::REPO,
        tag,
        &release::files(tag, arch),
        dir,
        token.as_deref(),
    )
    .map_err(|e| format!("download {tag} for {arch}: {e}"))
}

/// After the download, on the laptop: check the signature with `verify`, read
/// which programs the release dropped from the tarball's listing, then put
/// the release on the host ([`install_steps`]). A listing that fails stops
/// before anything is copied.
#[allow(clippy::too_many_arguments)]
pub fn put_on_host<R: Runner>(
    r: &R,
    target: &str,
    tag: &str,
    arch: &str,
    dir: &Path,
    preseed: Option<&Path>,
    verify: impl Fn(&[u8], &str, &str, &str) -> Result<(), String>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let [tarball, _, sig] = release::files(tag, arch);
    let data = std::fs::read(dir.join(&tarball)).map_err(|e| e.to_string())?;
    let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| e.to_string())?;
    verify(&data, &signature, tag, &tarball)?;
    say(&format!("{tarball}: the signature holds"));
    let listing = r
        .ask(
            "tar",
            &["-tzf".to_owned(), dir.join(&tarball).display().to_string()],
        )
        .map_err(|e| format!("tar -tzf {tarball}: {e}"))?;
    if !listing.ok() {
        return Err(format!("tar -tzf {tarball}: {}", listing.failure()));
    }
    let listing = String::from_utf8_lossy(&listing.stdout);
    let names: Vec<&str> = listing
        .lines()
        .map(|l| l.trim_start_matches("./"))
        .collect();
    // A directory of a program's name would land over the host's binary
    // and the host's tar would succeed, so it stops here.
    for p in release::MAY_DROP {
        if names
            .iter()
            .any(|l| l.strip_prefix(p).is_some_and(|rest| rest.starts_with('/')))
        {
            return Err(format!("{tarball}: {p} is a directory; nothing was copied"));
        }
    }
    let gone = release::dropped(tag, |p| names.contains(&p));
    for p in &gone {
        say(&format!(
            "{tag} has no {p}: the host's copy, if any, is left as it is"
        ));
    }
    crate::create::run_steps(
        r,
        &install_steps(target, tag, arch, dir, &gone, preseed)?,
        say,
    )
}

/// After the check: copy, unpack the programs into `/usr/local/bin` and
/// the skills into their own directory, replacing what was there, clean
/// up, and the preseed file when there is one. A program in `gone` (one the
/// release dropped) is not named.
pub fn install_steps(
    target: &str,
    tag: &str,
    arch: &str,
    dir: &Path,
    gone: &[&str],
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
    // Any other program the tarball lacks still makes tar fail.
    programs.extend(
        release::host_programs()?
            .into_iter()
            .filter(|p| !gone.contains(p)),
    );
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
