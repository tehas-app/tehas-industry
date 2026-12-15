//! `cargo xtask config-check --settings <path>`: proves on real settings
//! that a 1.0.x configuration loads in 2.0 once `industry upgrade` has
//! rewritten it, apart from the one exception in `docs/upgrade-2.0.md`
//! (tehas's old repository name as `release_repo`) (plan
//! `docs/plans/2026-11-22-clean-house.md`, "The config check"). A key that
//! 1.0 accepted and 2.0 removes loads ignored, and the load's note for it,
//! as each of the load's notes, is said as `note <instance>: <note>`: a
//! note is no failure.
//!
//! Each instance directory under the path (`settings::is_instance`) is
//! copied whole to a scratch folder and rewritten there with
//! `settings::copy` rewritten, the upgrade's own rewrite, then loaded with
//! `settings::load`, which checks every factory of it. The path itself
//! is only read. An instance is named by its directory under the path, and
//! a factory by its instance and its directory under `factories/`: an
//! instance that loads says `pass <instance>/<factory>` for each factory
//! it loaded, then `pass <instance>`, so the lines show what was covered.
//! A factory whose tehas tag is below the lowest 2.0 manages
//! (`provision::lifecycle::unsupported`, which `industry settings check`
//! and so the host's upgrade refuse) fails its instance with one line
//! naming it: it moves to that tehas under 1.0.x first.
//!
//! `--render <out>` also writes, for each factory of each instance that
//! loads, what provision pushes into its container into `<out>/<factory>/`:
//! the files of its directory tehas reads (`settings::instance_files`), with
//! `instance.env` as `settings::view::instance_env` makes it for `factory
//! create` and `factory upgrade`, and for a factory on the gateway the
//! `models.json` `factory create` writes for it, each chosen by
//! `settings::view::files`. Beside them, `env.redacted` names each
//! secret industry pushes into the factory's `~/.config/tehas/env` that the
//! settings name (`settings::view::secret_names`), one `NAME=<redacted>`
//! line each, never quoted and never a value. tehas's own config check can
//! then run on each directory, with `--env <out>/<factory>/env.redacted`.
//! A token a person keeps in industry's secrets for the factory is not
//! named: the render reads no secret, so it cannot vouch for one that
//! tehas's check requires, which a host's `industry doctor` checks instead.
//! provision's test `the_pushed_secrets_are_the_render_s_secret_names`
//! holds the list to what the push writes. An
//! instance that loads says `rendered <instance>/<factory>:
//! <path>` for each. Nothing is written for an instance that fails: its
//! factories are written into a staging directory inside `<out>` and moved
//! into place only once all are written. The render reads no secret: an app
//! ID only in industry's secrets fails the instance.

use std::path::{Path, PathBuf};

/// What the check found: its lines, in order, and whether any instance
/// failed. `refused` says why nothing was checked when `render` names a
/// directory the render cannot take, which the command exits 78 for.
#[derive(Debug, Default)]
pub struct Checked {
    pub lines: Vec<String>,
    pub failed: bool,
    pub refused: Option<String>,
}

/// The login a render writes for industry's app, which a factory with an
/// app of its own trusts as its millwright. Provision asks GitHub for it
/// with industry's key; the render reads no key, so it writes this stand-in,
/// of the shape tehas's rule takes (`<slug>[bot]`).
const MILLWRIGHT_STAND_IN: &str = "industry-app-stand-in[bot]";

/// The kit's word of the login's line, spelled as provision's create
/// spells it: a law in the tests below reads create's source and pins
/// the two spellings together, so the render cannot drift from the
/// install in silence.
const ADAPTER_UPSTREAM_LOGIN: &str = "adapter-upstream-login";

/// Check every instance under `settings`, copying each into `scratch`,
/// which must not be inside `settings`. A tree with no instance fails: the
/// check never passes on nothing. With `render`, each loaded factory's
/// pushed form goes into `render/<factory>/`; `render` must be outside
/// `settings` and empty or missing, else nothing is read and the result is
/// `refused`.
pub fn config_check(settings: &Path, scratch: &Path, render: Option<&Path>) -> Checked {
    let mut out = Checked::default();
    if let Some(why) = render.and_then(|r| render_refused(settings, r)) {
        out.refused = Some(why);
        return out;
    }
    // Held to the vendored kit's words, as the install and the upgrade
    // are: the render writes what provision would push.
    run(settings, scratch, render, &provision::kit_words(), out)
}

/// Why `render` cannot take a render of `settings`, if it cannot: inside
/// the checkout, or already holding files. Each path is resolved first, so
/// a `..` or a link does not hide where it is.
fn render_refused(settings: &Path, render: &Path) -> Option<String> {
    let (Ok(settings), Ok(out)) = (resolved(settings), resolved(render)) else {
        return Some(format!("{} cannot be resolved", render.display()));
    };
    if out.starts_with(&settings) {
        return Some(format!(
            "{} is inside the settings checkout; render outside it",
            render.display()
        ));
    }
    match std::fs::read_dir(&out).map(|mut entries| entries.next().is_some()) {
        Ok(true) => Some(format!(
            "{} is not empty; render into an empty or new directory",
            render.display()
        )),
        Ok(false) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(format!("{}: {e}", render.display())),
    }
}

/// `path` with its longest part that exists made canonical, and the rest
/// after it as written.
fn resolved(path: &Path) -> std::io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let mut base = path.as_path();
    let mut rest = Vec::new();
    loop {
        match base.canonicalize() {
            Ok(real) => return Ok(rest.iter().rev().fold(real, |p, part| p.join(part))),
            Err(e) => {
                let (Some(parent), Some(name)) = (base.parent(), base.file_name()) else {
                    return Err(e);
                };
                if name == ".." {
                    return Err(e);
                }
                rest.push(name.to_owned());
                base = parent;
            }
        }
    }
}

fn run(
    settings: &Path,
    scratch: &Path,
    render: Option<&Path>,
    words: &[&str],
    mut out: Checked,
) -> Checked {
    let fail = |out: &mut Checked, name: &str, why: &str| {
        out.lines.push(format!("fail {name}: {why}"));
        out.failed = true;
    };
    let whole = settings.display().to_string();
    if scratch.starts_with(settings) {
        fail(
            &mut out,
            &whole,
            "the scratch folder is inside the settings",
        );
        return out;
    }
    let found = match instances(settings) {
        Ok(found) => found,
        Err(e) => {
            fail(&mut out, &whole, &e);
            return out;
        }
    };
    if found.is_empty() {
        fail(
            &mut out,
            &whole,
            "no instance directory (one with industry.toml) under it",
        );
        return out;
    }
    for (i, dir) in found.iter().enumerate() {
        let name = instance_name(settings, dir);
        let copy = scratch.join(i.to_string());
        match check_one(dir, &copy, render.map(|r| (r, i)), words) {
            Ok(Loaded {
                changes,
                notes,
                factories,
            }) => {
                for c in changes {
                    out.lines.push(format!("changed {name}: {c}"));
                }
                for n in notes {
                    out.lines.push(format!("note {name}: {n}"));
                }
                for f in &factories {
                    out.lines.push(format!("pass {name}/{f}"));
                }
                if let Some(r) = render {
                    for f in &factories {
                        out.lines
                            .push(format!("rendered {name}/{f}: {}", r.join(f).display()));
                    }
                }
                out.lines.push(format!("pass {name}"));
            }
            Err((changes, why)) => {
                for c in changes {
                    out.lines.push(format!("changed {name}: {c}"));
                }
                fail(&mut out, &name, &why);
            }
        }
    }
    out
}

type Failed = (Vec<settings::Change>, String);

/// What an instance that loads gives.
struct Loaded {
    changes: Vec<settings::Change>,
    /// The load's notes, in its order.
    notes: Vec<String>,
    /// The factories loaded, in name order.
    factories: Vec<String>,
}

/// Copy `dir` to `copy` rewritten, and load it: the changes, the load's
/// notes and the factories loaded, or the changes made before the reason
/// it fails. With `render`, the render's directory and the instance's
/// number, each factory's pushed form is written there once every
/// factory's is made, held to the feature words `words`.
fn check_one(
    dir: &Path,
    copy: &Path,
    render: Option<(&Path, usize)>,
    words: &[&str],
) -> Result<Loaded, Failed> {
    let changes = settings::copy(dir, copy, true)
        .map(|r| r.map(|r| r.changes).unwrap_or_default())
        .map_err(|e| (Vec::new(), e))?;
    let s = match settings::load(copy) {
        Ok(s) => s,
        Err(p) => return Err((changes, one_line(&p.to_string()))),
    };
    let below = provision::lifecycle::unsupported(&s);
    if !below.is_empty() {
        return Err((changes, below.join("; ")));
    }
    if let Some((out, i)) = render {
        let made = s
            .factories
            .values()
            .map(|f| pushed_form(&s, f, words).map(|files| (f.name.clone(), files)))
            .collect::<Result<Vec<_>, String>>();
        let written = made.and_then(|made| write_forms(out, i, &made));
        if let Err(why) = written {
            return Err((changes, why));
        }
    }
    Ok(Loaded {
        changes,
        notes: s.notes,
        factories: s.factories.into_keys().collect(),
    })
}

/// A factory's pushed files, each by its name with its bytes.
type Form = Vec<(String, Vec<u8>)>;

/// The files provision pushes into factory `f`'s instance, by name: those
/// of its directory tehas reads, `instance.env` as industry pushes it, and
/// for a factory on the gateway industry's `models.json`
/// ([`settings::view::models`]). The plugin and upstream lines are held to
/// the feature words `words`, the vendored kit's in the command, as the
/// install holds them.
fn pushed_form(
    s: &settings::Settings,
    f: &settings::Factory,
    words: &[&str],
) -> Result<Form, String> {
    let at = |e: String| format!("{}: {e}", f.name);
    let env_path = f.dir.join("instance.env");
    let text = std::fs::read_to_string(&env_path).map_err(|e| at(format!("instance.env: {e}")))?;
    let models = s.model_lines(f).map_err(at)?;
    // The record's store read joins the edge with the page (#1759).
    let plugins = provision::create::plugin_push(s, f, &settings::PluginState::default(), words)
        .map_err(at)?;
    // With the word open and no upstream to give, the render fails as the
    // install stops: the reason names the factory already.
    let upstream = provision::create::upstream_push(s, f, words, &f.tag)?;
    let app_id = settings::view::acting_app_id(s, f).map_err(at)?;
    let size = &f.limits;
    let env = settings::view::instance_env(
        &text,
        &settings::view::Pushed {
            models: &models,
            app_id,
            // Due exactly when the factory has an app of its own
            // (`settings::view::Pushed::millwright`).
            millwright: f.app.as_ref().map(|_| MILLWRIGHT_STAND_IN),
            concurrency: size.concurrency,
            slice_containers: f.cycles,
            plugins: &plugins,
            upstream: upstream.as_ref().map(|u| &u.lines),
            // The render stands in for the login the install and the
            // upgrade ask of GitHub, the word as the kit will name it.
            // The command cannot ask: it renders settings, and never
            // reaches GitHub.
            bot_login: (upstream.is_some() && words.contains(&ADAPTER_UPSTREAM_LOGIN))
                .then_some(MILLWRIGHT_STAND_IN),
        },
    )
    .map_err(|e| at(format!("instance.env: {e}")))?;
    // The pushed copy names a secret by its variable only; one set in it
    // would land in the render, and in the factory. The upstream's lines
    // are industry's own, and `TEHAS_ADAPTER_UPSTREAM_CERT_KEY` names a
    // path on the machine, not a key: the factory's own text may set none
    // of them (`instance_env` refuses it), so only industry's are passed.
    let industry_wrote = |name: &str| {
        upstream.as_ref().is_some_and(|u| {
            u.lines
                .iter()
                .any(|l| l.split_once('=').is_some_and(|(n, _)| n == name))
        })
    };
    let secrets: Vec<String> = settings::secrets_in_env(&env)
        .into_iter()
        .filter(|name| !industry_wrote(name))
        .collect();
    if !secrets.is_empty() {
        return Err(at(format!(
            "the pushed instance.env sets {}, which look like secrets",
            secrets.join(", ")
        )));
    }
    let gateway = settings::view::models(s, f).map_err(at)?;
    let mut form: Form = settings::view::files(f, true)
        .into_iter()
        .map(|name| {
            let bytes = match (name.as_str(), &gateway) {
                ("instance.env", _) => env.clone().into_bytes(),
                (settings::MODELS, Some(models)) => models.clone().into_bytes(),
                _ => std::fs::read(f.dir.join(&name)).map_err(|e| at(format!("{name}: {e}")))?,
            };
            Ok((name, bytes))
        })
        .collect::<Result<_, String>>()?;
    // The secrets industry pushes into ~/.config/tehas/env, by name with no
    // value, for tehas's `config-check --env`, which counts each as set.
    let names = settings::view::secret_names(s, f).map_err(at)?;
    form.push((
        ENV_REDACTED.to_owned(),
        settings::view::redacted(&names).into_bytes(),
    ));
    Ok(form)
}

/// The file beside a rendered factory's pushed files that names the
/// secrets of its `~/.config/tehas/env`, each `NAME=<redacted>`.
pub const ENV_REDACTED: &str = "env.redacted";

/// Write instance `i`'s factories into `out/<factory>/`. Each is written
/// into `out/.staging-<i>/` first and moved into place only once all are
/// written, so a failed write leaves none of the instance's factories. A
/// rename that fails after them (on one file system, it does not for want
/// of space) leaves those moved before it. The staging directory goes
/// either way. A factory already there was written
/// by another instance of the same name, which is refused rather than
/// overwritten.
fn write_forms(out: &Path, i: usize, made: &[(String, Form)]) -> Result<(), String> {
    for (factory, _) in made {
        let dir = out.join(factory);
        if dir.exists() {
            return Err(format!(
                "{factory}: {} is already rendered from another instance",
                dir.display()
            ));
        }
    }
    let staging = out.join(format!(".staging-{i}"));
    let staged = stage(&staging, made).and_then(|()| {
        made.iter().try_for_each(|(factory, _)| {
            let to = out.join(factory);
            std::fs::rename(staging.join(factory), &to)
                .map_err(|e| format!("{}: {e}", to.display()))
        })
    });
    let _ = std::fs::remove_dir_all(&staging);
    staged
}

/// Write each factory's files into `staging/<factory>/`.
fn stage(staging: &Path, made: &[(String, Form)]) -> Result<(), String> {
    for (factory, files) in made {
        let dir = staging.join(factory);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (name, bytes) in files {
            let path = dir.join(name);
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// The name of the instance at `dir`: its path under `settings`, or the
/// last part of `settings` when it is the instance itself.
fn instance_name(settings: &Path, dir: &Path) -> String {
    match dir.strip_prefix(settings) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        _ => settings
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| settings.display().to_string()),
    }
}

/// Every directory under `settings`, itself included, that holds an
/// `industry.toml`, in path order. A directory found is not searched
/// further, and `.git` is never searched.
fn instances(settings: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    walk(settings, &mut found)?;
    found.sort();
    Ok(found)
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    if settings::is_instance(dir) {
        found.push(dir.to_owned());
        return Ok(());
    }
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = e.path();
        if e.file_name() != ".git" && path.is_dir() {
            walk(&path, found)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The acme fixture, rewritten and loaded in a directory of its own.
    fn acme() -> (testing::TestDir, settings::Settings) {
        let dir = testing::TestDir::new("xtask-config-check-upstream");
        let tree = dir.join("acme");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config-check/acme");
        settings::copy(&fixture, &tree, true).unwrap();
        let s = settings::load(&tree).unwrap();
        (dir, s)
    }

    /// `s` with its gateway's adapter listener on 8481, named `name`, with
    /// a current and a next pin.
    fn listener(mut s: settings::Settings, name: Option<&str>) -> settings::Settings {
        let g = s.gateway.as_mut().unwrap();
        g.adapter_listen = Some("192.0.2.1:8481".parse().unwrap());
        g.adapter_name = name.map(str::to_owned);
        g.adapter_server_spki = vec![[0x11; 32], [0x22; 32]];
        s
    }

    /// acme-web's rendered instance.env, held to `words`.
    fn env(s: &settings::Settings, words: &[&str]) -> Result<String, String> {
        let form = pushed_form(s, &s.factories["acme-web"], words)?;
        let (_, bytes) = form.into_iter().find(|(n, _)| n == "instance.env").unwrap();
        Ok(String::from_utf8(bytes).unwrap())
    }

    /// The kit's words with the adapter upstream's word opened and the
    /// login's word held closed: at the kit's pin the kit lists the
    /// login's word too, and these laws hold the four-line path with it
    /// shut.
    fn open() -> Vec<&'static str> {
        let mut words = provision::kit_words();
        words.push(provision::ADAPTER_UPSTREAM);
        words.retain(|w| *w != ADAPTER_UPSTREAM_LOGIN);
        words
    }

    /// The kit's words with the adapter upstream's word taken out: the
    /// fixture of a kit that keeps the upstream closed, as every kit did
    /// before its words listed the upstream.
    fn closed() -> Vec<&'static str> {
        provision::kit_words()
            .into_iter()
            .filter(|w| *w != provision::ADAPTER_UPSTREAM)
            .collect()
    }

    /// The render and the install spell the login's word one way: the
    /// constant above equals the one provision's create declares, read
    /// from its source, so a rename in one place stops the gate here
    /// instead of letting the render write a block on a word the kit
    /// would refuse.
    #[test]
    fn the_login_word_is_spelled_one_way_in_both_places() {
        let create = include_str!("../../provision/src/create.rs");
        let declared = format!("const ADAPTER_UPSTREAM_LOGIN: &str = {ADAPTER_UPSTREAM_LOGIN:?};");
        assert!(
            create.contains(&declared),
            "provision's create no longer declares the login's word as this file spells it"
        );
    }

    /// With a kit's words that keep the upstream closed a named listener
    /// changes nothing the render writes, nor with the word open for a
    /// factory whose tag is before the vendored kit's. With the word open
    /// and the tag at or past the kit's the render writes the four lines
    /// the install pushes, between the app's line and the size's, and
    /// nothing else changes (the render law
    /// `the_render_writes_what_provision_pushes` with the word closed and
    /// open). The vendored kit's own words open the upstream and the
    /// login, so the render on them writes the five lines, as the install
    /// does: the law of the fifth line beside this one holds that render.
    #[test]
    fn the_render_writes_the_upstream_only_with_the_word_open() {
        assert!(provision::kit_words().contains(&provision::ADAPTER_UPSTREAM));
        let (dir, s) = acme();
        let plain = env(&s, &closed()).unwrap();
        assert!(!plain.contains("TEHAS_ADAPTER_UPSTREAM"), "{plain}");
        let mut named = listener(s, Some("gw.example.org"));
        assert_eq!(env(&named, &closed()).unwrap(), plain);
        assert_eq!(named.factories["acme-web"].tag, "v2.0.0-rc.1");
        assert_eq!(env(&named, &open()).unwrap(), plain);
        named.factories.get_mut("acme-web").unwrap().tag = "v2.31.0".to_owned();
        // The closed kit renders the on-path factory plain: a named
        // listener and no client files change nothing the render writes,
        // no refusal and no line.
        assert_eq!(
            env(&named, &closed()).unwrap(),
            plain,
            "the closed kit renders plain"
        );
        // On the path the render reads the factory's client files as the
        // install does, and refuses where it refuses.
        client(&dir, named.factories.get_mut("acme-web").unwrap());
        let pair = env(&named, &open()).unwrap();
        // The kit's own words open the login too, so they answer the
        // open fixture with the word opened, not the closed four lines:
        // the law of the fifth line holds what those five are.
        assert_eq!(
            env(&named, &provision::kit_words()).unwrap(),
            env(&named, &login_open()).unwrap()
        );
        let size = "# Set by industry from the factory's size.\n";
        let block = format!(
            "# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n\
             TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
             TEHAS_ADAPTER_UPSTREAM_SPKI=\"{} {}\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n{size}",
            "11".repeat(32),
            "22".repeat(32)
        );
        assert_eq!(pair, plain.replace(size, &block));
        named
            .factories
            .get_mut("acme-web")
            .unwrap()
            .adapter_client_key = None;
        let why = env(&named, &open()).unwrap_err();
        assert!(
            why.starts_with(
                "acme-web: factories/acme-web/factory.toml: adapter_client_key is not set"
            ),
            "{why}"
        );
    }

    /// The kit's words with the adapter upstream's word opened and the
    /// word that loads the login's line opened with it: at the kit's pin
    /// the kit lists both words, so these are the kit's own words.
    fn login_open() -> Vec<&'static str> {
        let mut words = open();
        words.push(ADAPTER_UPSTREAM_LOGIN);
        words
    }

    /// With the login's word open beside the upstream's the render opens
    /// the block to its five lines: the login the gateway's minted tokens
    /// act as, the command's stand-in for the one provision asks GitHub
    /// for, quoted after the certificate's pair under the comment that
    /// names it. Without the word the block stays the four lines, and
    /// without the upstream's word the login's word alone writes nothing.
    #[test]
    fn the_render_writes_the_fifth_line_only_with_the_login_word() {
        let (dir, s) = acme();
        let mut named = listener(s, Some("gw.example.org"));
        named.factories.get_mut("acme-web").unwrap().tag = "v2.31.0".to_owned();
        client(&dir, named.factories.get_mut("acme-web").unwrap());
        let plain = env(&named, &closed()).unwrap();
        let four = env(&named, &open()).unwrap();
        assert!(!four.contains("TEHAS_BOT_LOGIN"), "{four}");
        let size = "# Set by industry from the factory's size.\n";
        let four_tail = format!(
            "# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n\
             TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
             TEHAS_ADAPTER_UPSTREAM_SPKI=\"{} {}\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n{size}TEHAS_MAX_CYCLES=1\n",
            "11".repeat(32),
            "22".repeat(32)
        );
        let five_tail = format!(
            "# Set by industry: the gateway's adapter listener, its pins, the client certificate and the login its tokens act as.\n\
             TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
             TEHAS_ADAPTER_UPSTREAM_SPKI=\"{} {}\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n\
             TEHAS_BOT_LOGIN=\"{MILLWRIGHT_STAND_IN}\"\n{size}TEHAS_MAX_CYCLES=1\n",
            "11".repeat(32),
            "22".repeat(32)
        );
        assert!(four.ends_with(&four_tail), "{four}");
        let five = env(&named, &login_open()).unwrap();
        assert!(five.ends_with(&five_tail), "{five}");
        // The kit's own words open both words, so they render the five.
        assert_eq!(env(&named, &provision::kit_words()).unwrap(), five);
        // The five lines are the four with the comment naming the login and
        // the line added beside the certificate's pair, nothing else
        // changing.
        assert_eq!(four, five.replace(&five_tail, &four_tail));
        // The login's word names the line, never the upstream: with the
        // upstream's word closed the render writes neither.
        let mut closed_login = closed();
        closed_login.push(ADAPTER_UPSTREAM_LOGIN);
        let none = env(&named, &closed_login).unwrap();
        assert!(!none.contains("TEHAS_BOT_LOGIN"), "{none}");
        assert_eq!(none, plain);
    }

    /// The p256 certificate and key of the settings' fixtures, copied into
    /// `dir` (the key mode 0600) and given to `f` with their pin.
    fn client(dir: &testing::TestDir, f: &mut settings::Factory) {
        use std::os::unix::fs::PermissionsExt;
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/adapter-upstream/keys");
        let at = dir.join("client");
        std::fs::create_dir_all(&at).unwrap();
        for ext in ["pem", "key"] {
            std::fs::copy(
                fixtures.join(format!("p256.{ext}")),
                at.join(format!("client.{ext}")),
            )
            .unwrap();
        }
        std::fs::set_permissions(
            at.join("client.key"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        let hex = std::fs::read_to_string(fixtures.join("p256.spki")).unwrap();
        let mut pin = [0u8; 32];
        for (i, b) in pin.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex.trim()[2 * i..2 * i + 2], 16).unwrap();
        }
        f.adapter_spki = vec![pin];
        f.adapter_client_cert = Some(at.join("client.pem"));
        f.adapter_client_key = Some(at.join("client.key"));
    }

    /// A listener with no name is the path's own trouble: a factory that
    /// names its client pair reaches the adapter listener, and its render
    /// fails with why, as the install stops; the vendored kit's own words
    /// open the upstream, so they fail the render too. A factory that
    /// names neither half of the pair is no factory on the path (the opt
    /// in of tehas-app/tehas-industry#2834): the same words render it as
    /// they always did, with no upstream line.
    #[test]
    fn the_unnamed_listener_is_refused_only_of_a_factory_that_names_the_pair() {
        let (_dir, s) = acme();
        let plain = env(&s, &closed()).unwrap();
        let unnamed = listener(s, None);
        let none = env(&unnamed, &open()).unwrap();
        assert_eq!(none, plain, "a factory that has to work names neither");
        assert!(!none.contains("TEHAS_ADAPTER_UPSTREAM"), "{none}");
        assert_eq!(env(&unnamed, &closed()).unwrap(), plain);
        let (dir, s) = acme();
        let mut asked = listener(s, None);
        asked
            .factories
            .get_mut("acme-web")
            .unwrap()
            .tag = "v2.31.0".to_owned();
        client(&dir, asked.factories.get_mut("acme-web").unwrap());
        assert_eq!(
            env(&asked, &open()),
            Err("acme-web: industry.toml: gateway adapter_listen is set without adapter_name: a factory reaches the adapter listener by a host name, never an address".to_owned())
        );
        assert_eq!(
            env(&asked, &provision::kit_words()),
            env(&asked, &open())
        );
    }
}
