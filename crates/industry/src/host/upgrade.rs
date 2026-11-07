//! `industry upgrade` (spec, "upgrade"): when a person runs it. The release
//! is checked before anything changes, the programs and foreman's skills
//! before it are kept as `.prev`, and a failed check puts them back. Then,
//! when foreman's container is there, `foreman create` gives it the new
//! programs and skills and restarts foreman. It never touches a factory.

use std::path::Path;

use super::answers;
use super::check;
use super::cli::elevate_foreman;
use super::creds;
use super::layout::Layout;
use super::release;
use super::settings_phase;
use crate::create::{Runner, Step, run_steps};

/// The programs every release has had, there on any host `init` set up.
const PROGRAMS: [&str; 2] = ["industry", "industry-gateway"];
/// The programs a host from an earlier release may not have: foreman's,
/// and the skills beside them come from the same release, the concierge's
/// and the wizard's.
const ADDED_PROGRAMS: [&str; 5] = [
    crate::foreman::PROGRAMS[0],
    crate::foreman::PROGRAMS[1],
    crate::foreman::PROGRAMS[2],
    crate::concierge::PROGRAM,
    crate::wizard::PROGRAM,
];

/// What was in place before the swap, so a rollback puts back only that and
/// takes away what the host did not have.
struct Kept {
    added: Vec<&'static str>,
    skills: bool,
}

/// The version as it sorts: a release candidate `-rc.N` comes before its
/// version, and rc.10 after rc.9.
fn version(v: &str) -> Result<(u64, u64, u64, bool, u64), String> {
    let wrong = || format!("{v:?} is not a version (vX.Y.Z or vX.Y.Z-rc.N)");
    let bare = v.strip_prefix('v').unwrap_or(v);
    let (bare, rc) = match bare.split_once("-rc.") {
        Some((b, n)) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => {
            (b, Some(n.parse::<u64>().map_err(|_| wrong())?))
        }
        Some(_) => return Err(wrong()),
        None => (bare, None),
    };
    let parts: Vec<u64> = bare
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| wrong())?;
    match parts.as_slice() {
        [a, b, c] => Ok((*a, *b, *c, rc.is_none(), rc.unwrap_or(0))),
        _ => Err(wrong()),
    }
}

/// Whether `wanted` is newer than `current`.
pub fn newer(current: &str, wanted: &str) -> Result<bool, String> {
    Ok(version(wanted)? > version(current)?)
}

fn s(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| (*x).to_owned()).collect()
}

fn output<R: Runner>(
    r: &R,
    what: &str,
    program: &str,
    args: &[String],
    env: &[(String, String)],
) -> Result<String, String> {
    let out = r
        .ask_env(program, args, env)
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// What industry reads its own releases with: a token of its app's
/// installation when the shared secrets name one, else `GH_TOKEN`.
pub fn github_token<R: Runner>(r: &R, tokens: &str) -> Result<String, String> {
    let get = |name: &str| settings::envfile::value_of(tokens, name);
    match github_app::credentials(get)? {
        Some(c) => crate::github_app::mint(r, c.id, c.installation, &c.pem, github_app::now()),
        None => get("GH_TOKEN").ok_or_else(|| {
            format!(
                "neither {} nor GH_TOKEN is in industry's secrets",
                github_app::ID
            )
        }),
    }
}

/// Upgrade to `wanted`, or the newest release. `verify` checks the
/// downloaded files of a tag and an architecture in a directory: the
/// release key in use, a stub in the tests.
pub fn run<R: Runner>(
    r: &R,
    l: &Layout,
    wanted: Option<&str>,
    force: bool,
    verify: impl Fn(&Path, &str, &str) -> Result<(), String>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let a = answers::load(l)?.ok_or("init has not run on this host")?;
    let dir = settings_phase::settings_dir(l, &a);
    let tokens = creds::read(r, l, &creds::layer(None))?;
    let token = github_token(r, &tokens)?;
    let env = vec![("GH_TOKEN".to_owned(), token)];

    let tag = match wanted {
        Some(t) => t.to_owned(),
        None => output(
            r,
            "the newest release",
            "gh",
            &s(&[
                "release",
                "view",
                "-R",
                release::REPO,
                "--json",
                "tagName",
                "-q",
                ".tagName",
            ]),
            &env,
        )?,
    };
    let current = release::version();
    if !newer(current, &tag)? && !force {
        return Err(format!(
            "{tag} is not newer than this program's v{current}; --force to move to it anyway"
        ));
    }
    let arch = release::arch(&output(r, "the architecture", "uname", &s(&["-m"]), &[])?)?;

    let work = l.home().join("upgrade");
    let new = work.join("new");
    let bin = l.bin();
    let mut fetch = super::bootstrap::download(&tag, arch, &work);
    fetch.env = env;
    let tarball = work.join(release::tarball(&tag, arch));
    run_steps(
        r,
        &[
            // An upgrade that stopped after its unpack leaves its release
            // here, and the skills are copied as a whole directory: a file
            // left from that release would be installed with this one.
            Step::new(
                "clear what an earlier upgrade left",
                "rm",
                vec!["-rf".into(), path(&work)],
            ),
            Step::new(
                "a directory for the release",
                "install",
                vec![
                    "-d".into(),
                    "-m".into(),
                    "0700".into(),
                    new.display().to_string(),
                ],
            ),
            fetch,
        ],
        say,
    )?;
    verify(&work, &tag, arch)?;
    run_steps(
        r,
        &[Step::new(
            "unpack it",
            "tar",
            vec![
                "-xzf".into(),
                tarball.display().to_string(),
                "-C".into(),
                new.display().to_string(),
            ],
        )],
        say,
    )?;
    let check_settings = vec![
        "settings".to_owned(),
        "check".to_owned(),
        "--repo".to_owned(),
        dir.display().to_string(),
    ];
    let accepted = r
        .ask(&new.join("industry").display().to_string(), &check_settings)
        .is_ok_and(|o| o.ok());
    if !accepted {
        return Err(format!(
            "{tag} refuses the settings in {}; nothing was changed",
            dir.display()
        ));
    }

    let kept = Kept {
        added: ADDED_PROGRAMS
            .into_iter()
            .filter(|p| bin.join(p).is_file())
            .collect(),
        skills: l.skills().is_dir(),
    };
    let (keep, put) = swap(l, &new, &tag, &kept);
    // A copy that fails here has changed nothing in use, so nothing goes
    // back: a rollback would put a partial copy over what works.
    run_steps(r, &keep, say).map_err(|e| format!("{e}; nothing was changed"))?;
    if let Err(e) = run_steps(r, &put, say) {
        // Halfway is worse than either release: the old ones go back.
        restore(r, l, &kept, say)?;
        return Err(format!("{e}; v{current} is back in place"));
    }
    let s = settings_phase::load(&dir)?;
    match settle(r, l, &s, say) {
        Ok(()) => {
            let _ = r.ask("rm", &["-rf".to_owned(), path(&work)]);
            say(&format!("upgraded to {tag}"));
            foreman(r, l, &s, &dir, say).map_err(|e| {
                format!(
                    "upgraded to {tag}, but foreman's container did not take it: {e}\n\
                     foreman still runs the old release: sudo industry foreman create"
                )
            })
        }
        Err(failed) => {
            say(&format!("{tag} failed its check; putting v{current} back"));
            restore(r, l, &kept, say).map_err(|e| format!("{failed}\nand putting it back: {e}"))?;
            let _ = settle(r, l, &s, say);
            Err(failed)
        }
    }
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

fn prev(p: &Path) -> std::path::PathBuf {
    let mut name = p.file_name().unwrap_or_default().to_owned();
    name.push(".prev");
    p.with_file_name(name)
}

/// The steps that keep what is there as `.prev`, and those that put the
/// release's programs and skills in place. The skills are replaced, not
/// merged, so a skill or file the release dropped does not stay.
fn swap(l: &Layout, new: &Path, tag: &str, kept: &Kept) -> (Vec<Step>, Vec<Step>) {
    let bin = l.bin();
    let skills = l.skills();
    let mut keep = Vec::new();
    for p in PROGRAMS.iter().chain(&kept.added) {
        keep.push(Step::new(
            &format!("keep {p} as {p}.prev"),
            "cp",
            vec!["-p".into(), path(&bin.join(p)), path(&prev(&bin.join(p)))],
        ));
    }
    if kept.skills {
        keep.extend([
            Step::new(
                "clear the skills kept before",
                "rm",
                vec!["-rf".into(), path(&prev(&skills))],
            ),
            Step::new(
                "keep the skills as skills.prev",
                "cp",
                vec!["-a".into(), path(&skills), path(&prev(&skills))],
            ),
        ]);
    }
    let mut put = Vec::new();
    for p in PROGRAMS.iter().chain(&ADDED_PROGRAMS) {
        put.push(Step::new(
            &format!("put {tag}'s {p} in place"),
            "install",
            vec![
                "-m".into(),
                "0755".into(),
                path(&new.join(p)),
                path(&bin.join(p)),
            ],
        ));
    }
    let parent = skills.parent().unwrap_or(&skills).to_owned();
    put.extend([
        Step::new(
            "a directory for the skills",
            "install",
            vec!["-d".into(), "-m".into(), "0755".into(), path(&parent)],
        ),
        Step::new("clear the skills", "rm", vec!["-rf".into(), path(&skills)]),
        Step::new(
            &format!("put {tag}'s skills in place"),
            "cp",
            vec!["-a".into(), path(&new.join("skills")), path(&skills)],
        ),
    ]);
    (keep, put)
}

/// What was kept as `.prev` put back in place, and what the host did not
/// have before taken away.
fn restore<R: Runner>(
    r: &R,
    l: &Layout,
    kept: &Kept,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let bin = l.bin();
    let skills = l.skills();
    let mut back = Vec::new();
    for p in PROGRAMS.iter().chain(&ADDED_PROGRAMS) {
        let at = bin.join(p);
        back.push(if PROGRAMS.contains(p) || kept.added.contains(p) {
            Step::new(
                &format!("put {p}.prev back"),
                "install",
                vec!["-m".into(), "0755".into(), path(&prev(&at)), path(&at)],
            )
        } else {
            Step::new(
                &format!("take away {p}, which was not here"),
                "rm",
                vec!["-f".into(), path(&at)],
            )
        });
    }
    back.push(Step::new(
        "clear the new skills",
        "rm",
        vec!["-rf".into(), path(&skills)],
    ));
    if kept.skills {
        back.push(Step::new(
            "put the skills back",
            "cp",
            vec!["-a".into(), path(&prev(&skills)), path(&skills)],
        ));
    }
    run_steps(r, &back, say)
}

/// Foreman's container brought up to date by the program now in place,
/// when the settings have foreman and its container is there: the host's
/// copies of its programs and skills are new, but foreman runs the copies
/// in the container until `foreman create` puts them there. That step is
/// safe to repeat and restarts foreman only when what it installs changed.
/// A container that is not there is left to a person's `foreman create`: an
/// upgrade makes nothing new.
fn foreman<R: Runner>(
    r: &R,
    l: &Layout,
    current: &settings::Settings,
    dir: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if current.foreman.is_none() {
        return Ok(());
    }
    // Under either name: foreman create renames one made as millwright.
    let there = [crate::foreman::CONTAINER, crate::foreman::OLD_CONTAINER]
        .iter()
        .any(|c| r.ask("incus", &s(&["info", c])).is_ok_and(|o| o.ok()));
    if !there {
        say("no foreman container here; foreman create makes it");
        return Ok(());
    }
    let layer = l
        .credstore()
        .join(creds::layer(Some(settings::MILLWRIGHT)))
        .is_file();
    run_steps(
        r,
        &[Step::new(
            "bring foreman's container up to date",
            "systemd-run",
            elevate_foreman(l, dir, layer),
        )],
        say,
    )
}

/// The units from the program in place, restarted, then the check.
fn settle<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let industry = l.bin().join("industry").display().to_string();
    let out = r
        .run(&industry, &["init".to_owned(), "--units-only".to_owned()])
        .map_err(|e| format!("the units: {e}"))?;
    if !out.ok() {
        return Err(format!("the units: {}", out.failure()));
    }
    let restart: Vec<Step> = check::running(s)
        .into_iter()
        .map(|u| {
            Step::new(
                &format!("restart {u}"),
                "systemctl",
                vec!["try-restart".into(), u.to_owned()],
            )
        })
        .collect();
    run_steps(r, &restart, say)?;
    check::run(r, l, s, say).map_err(|lines| lines.join("\n"))
}
