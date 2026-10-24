//! `industry upgrade` (spec, "upgrade"): when a person runs it. The release
//! is checked before anything changes, the programs before it are kept as
//! `.prev`, and a failed check puts them back. It never touches a factory.

use std::path::Path;

use super::answers;
use super::check;
use super::creds;
use super::layout::Layout;
use super::release;
use super::settings_phase;
use crate::create::{Runner, Step, run_steps};

const PROGRAMS: [&str; 2] = ["industry", "industry-gateway"];

fn version(v: &str) -> Result<(u64, u64, u64), String> {
    let bare = v.strip_prefix('v').unwrap_or(v);
    let parts: Vec<u64> = bare
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| format!("{v:?} is not a version (vX.Y.Z)"))?;
    match parts.as_slice() {
        [a, b, c] => Ok((*a, *b, *c)),
        _ => Err(format!("{v:?} is not a version (vX.Y.Z)")),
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

    let path = |p: &Path| p.display().to_string();
    let mut swap = Vec::new();
    for p in PROGRAMS {
        swap.push(Step::new(
            &format!("keep {p} as {p}.prev"),
            "cp",
            vec![
                "-p".into(),
                path(&bin.join(p)),
                path(&bin.join(format!("{p}.prev"))),
            ],
        ));
    }
    for p in PROGRAMS {
        swap.push(Step::new(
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
    if let Err(e) = run_steps(r, &swap, say) {
        // Halfway is worse than either release: the old programs go back.
        restore(r, &bin, say)?;
        return Err(format!("{e}; v{current} is back in place"));
    }
    let s = settings_phase::load(&dir)?;
    match settle(r, l, &s, say) {
        Ok(()) => {
            let _ = r.ask("rm", &["-rf".to_owned(), path(&work)]);
            say(&format!("upgraded to {tag}"));
            Ok(())
        }
        Err(failed) => {
            say(&format!("{tag} failed its check; putting v{current} back"));
            restore(r, &bin, say).map_err(|e| format!("{failed}\nand putting it back: {e}"))?;
            let _ = settle(r, l, &s, say);
            Err(failed)
        }
    }
}

/// The programs kept as `.prev` put back in place.
fn restore<R: Runner>(r: &R, bin: &Path, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let path = |p: &Path| p.display().to_string();
    let back: Vec<Step> = PROGRAMS
        .iter()
        .map(|p| {
            Step::new(
                &format!("put {p}.prev back"),
                "install",
                vec![
                    "-m".into(),
                    "0755".into(),
                    path(&bin.join(format!("{p}.prev"))),
                    path(&bin.join(p)),
                ],
            )
        })
        .collect();
    run_steps(r, &back, say)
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
