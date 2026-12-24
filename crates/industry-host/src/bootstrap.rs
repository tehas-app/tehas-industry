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

/// The programs the checked tarball of `tag` in `dir` gives a host. A release
/// older than `own`, this program's version, has none that came later, and is
/// taken without them; of any other each is named, and one that is missing
/// stops the unpacking.
pub fn programs_of(
    tag: &str,
    arch: &str,
    dir: &Path,
    own: &str,
) -> Result<Vec<&'static str>, String> {
    let mut programs = release::host_programs()?;
    if super::upgrade::version(tag)? >= super::upgrade::version(own)? {
        return Ok(programs);
    }
    let tarball = dir.join(provision::layout::tarball(tag, arch));
    let shown = tarball.display().to_string();
    let file = std::fs::File::open(&tarball).map_err(|e| format!("{shown}: {e}"))?;
    let folder = provision::layout::top_folder(tag);
    let new_shape = provision::layout::release_is_new(tag);
    let mut has = Vec::new();
    provision::layout::walk_release(
        std::io::BufReader::new(file),
        &shown,
        new_shape.then_some(folder.as_str()),
        |e| -> Result<(), provision::layout::EntryRefusal> {
            has.push(e.path.to_owned());
            Ok(())
        },
    )?;
    programs.retain(|p| has.contains(&member(tag, p)));
    if !programs.contains(&"industry") {
        return Err(format!("{shown} holds no industry"));
    }
    Ok(programs)
}

/// Where the tarball of `tag` holds `program`.
fn member(tag: &str, program: &str) -> String {
    if provision::layout::release_is_new(tag) {
        format!("{}/bin/{program}", provision::layout::top_folder(tag))
    } else {
        program.to_owned()
    }
}

/// After the check: copy, unpack `programs` ([`programs_of`]) into
/// `/usr/local/bin` and the skills into their own directory, replacing what was there, clean
/// up, and the preseed file when there is one.
pub fn install_steps(
    target: &str,
    tag: &str,
    arch: &str,
    dir: &Path,
    programs: &[&str],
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
    // The new package stands its members under the one top folder: each
    // read strips the folders above what the host wants by its own hand,
    // and nothing is read from a flat top. The flat package is read as it
    // always was.
    let new_shape = provision::layout::release_is_new(tag);
    let top = provision::layout::top_folder(tag);
    let mut unpack = vec!["sudo", "tar", "-xzf", &remote, "-C", &bin];
    let members: Vec<String>;
    if new_shape {
        unpack.push("--strip-components=2");
        // Named one by one: a bare tar would unpack the laptop's program too.
        members = programs.iter().map(|p| member(tag, p)).collect();
        unpack.extend(members.iter().map(String::as_str));
    } else {
        // Named one by one: a bare tar would unpack the laptop's program too.
        unpack.extend(programs);
        // The adapter's files travel as one uncompressed tar of their own,
        // kept where the programs are; the release carries none for a
        // machine of another kind.
        if arch == "x86_64" {
            unpack.push(super::adapter::ADAPTER_FILES);
        }
    }
    let skill_top;
    let skill_member: &str = if new_shape {
        skill_top = format!("{top}/skills");
        &skill_top
    } else {
        "skills"
    };
    let mut skill_args = vec!["sudo", "tar", "-xzf", &remote, "-C", &share];
    if new_shape {
        skill_args.push("--strip-components=1");
    }
    skill_args.push(skill_member);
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
        ssh("install the programs", &unpack),
        ssh(
            "a directory for the skills",
            &["sudo", "install", "-d", "-m", "0755", &share],
        ),
        // Replaced, not merged, so a skill or file the release dropped does
        // not stay.
        ssh("clear the skills", &["sudo", "rm", "-rf", &skills]),
        ssh("install the skills", &skill_args),
    ];
    // The new shape hands the adapter's files from under its top into the
    // installer folder of its tag, where the release's own init reads them
    // before any flat tar in the programs folder: made new, and
    // written by root's own hand alone. The release carries none for a
    // machine of another kind.
    if new_shape && arch == "x86_64" {
        let dir = super::adapter::program_dir(&host, tag)
            .display()
            .to_string();
        let member = format!("{top}/adapter");
        steps.push(ssh(
            "clear the adapter folder",
            &["sudo", "rm", "-rf", &dir],
        ));
        steps.push(ssh(
            "a directory for the adapter's files",
            &["sudo", "install", "-d", "-m", "0755", &dir],
        ));
        steps.push(ssh(
            "install the adapter's files",
            &[
                "sudo",
                "tar",
                "-xzf",
                &remote,
                "-C",
                &dir,
                "--strip-components=2",
                &member,
            ],
        ));
    }
    steps.push(ssh("remove the copy", &["rm", "-f", &remote]));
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
