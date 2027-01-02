//! What install.sh finds wrong with the instance before it changes anything.
//!
//!   console update findings <euid> [<bash>]
//!
//! One line per finding on standard output, each opening with `tehas: `, and
//! exit 78 when there is one; exit 0 when there is none. A warning of the load,
//! such as a setting that is no longer used, is a line that opens with
//! `tehas: warning: `, printed before the findings: it is shown, and it is not
//! a finding, so it alone leaves the exit 0. What
//! instance.env prints itself is not shown, as `console settings load` leaves
//! it out. `<euid>` and `<bash>`
//! are what lib/config.sh gives `console settings load`.
//!
//! In order, and the first two stop at their first finding:
//!
//! 1. ~/.config/tehas/env and ~/.config/tehas/instance-dir, the instance
//!    directory, its instance.env and its sandbox.Dockerfile are
//!    the tehas user's own: owned by this account, writable by nobody else, and
//!    by a group only when it is the account's own primary group. A symlink is
//!    judged by the file it points at, and a file that is not there is the
//!    load's to name. instance.env is shell that every command runs, and the
//!    Dockerfile's bytes are built into the image every cycle runs, so a file
//!    another account can write is refused before it is sourced.
//! 2. The settings load (tehas_load), and every setting an instance has to set
//!    itself is set and valid, and the pi-rukas it follows is one this release
//!    can run (tehas_require_instance_settings). As the load
//!    does, every line of instance.env and ~/.config/tehas/env that sets a
//!    setting tehas 1.0 renamed or removed is listed (settings::refused), each
//!    with its new key or why it went, so a 0.30 instance is put right in one
//!    edit before anything is installed. So is every line that switches on,
//!    or sets a setting of, a feature this release is still building, such
//!    as TEHAS_PLUGIN=on.
//! 3. The instance's models.json is there and holds JSON. It lists every model
//!    the agents use (`tehas_core::models::used`) under the provider each uses, every key it
//!    names is a word or a set token (tehas_core::models::keys_ok), and it lists
//!    the session model the product's `.pi/settings.json` names, when it names
//!    one and the instance's own settings of Pi trust every project: else no
//!    cycle reads that file, and it holds no install up.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use tehas_core::git_call;
use tehas_core::kept::{self, Folder};
use tehas_core::models;
use tehas_core::sandbox::{
    asks_for_merges, cycles_read_the_product_settings, CYCLE_MERGE, WORK_FILE,
};
use tehas_core::settings::load::Vars;

use super::{say, tell};
use crate::{account, settings};

/// What opens a warning's line. install.sh shows such a line and does not
/// count it as a finding.
pub(crate) const WARNING: &str = "tehas: warning: ";

/// Who may own and write the settings.
pub(crate) struct Me {
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub name: String,
}

impl Me {
    /// The account of this run.
    pub fn this_account() -> Me {
        Me {
            uid: account::uid(),
            gid: account::gid(),
            name: account::name(),
        }
    }
}

pub fn verb(given: &[String]) -> u8 {
    let (uid, bash) = match given {
        [uid] => (uid.as_str(), "bash"),
        [uid, bash] => (uid.as_str(), bash.as_str()),
        _ => {
            tell("console update findings: usage: <euid> [<bash>]");
            return 64;
        }
    };
    let me = Me::this_account();
    let mut warned = Vec::new();
    let mut loaded = None;
    let mut found = findings(settings::this_environment(), &me, bash, |vars| {
        settings::load_keeping_warnings(vars, uid, bash, &mut warned)
            .map_err(|line| format!("tehas: {line}"))?;
        loaded = Some(vars.clone());
        Ok(())
    });
    // Last, and not in `findings`: it may ask upstream.
    if found.is_empty() {
        found.extend(loaded.as_ref().and_then(crate::rukas::too_old));
    }
    warned.extend(loaded.as_ref().and_then(merge_not_allowed));
    for line in &warned {
        say(&format!("{WARNING}{line}"));
    }
    for line in &found {
        say(line);
    }
    if found.is_empty() {
        0
    } else {
        78
    }
}

/// Every finding about the instance `vars` names, in the order of the module's
/// list. `load` is tehas_load on the variables, Err its line.
pub(crate) fn findings(
    vars: Vars,
    me: &Me,
    bash: &str,
    load: impl FnOnce(&mut Vars) -> Result<(), String>,
) -> Vec<String> {
    let dir = settings::instance_dir(&vars);
    let config = Folder::of_home(Path::new(&vars.text("HOME")));
    for file in [
        config.file(kept::ENV),
        config.file(kept::INSTANCE_DIR),
        dir.bare_path().to_path_buf(),
        dir.file(kept::INSTANCE_ENV),
        dir.file(kept::SANDBOX),
    ] {
        if let Some(line) = not_ours(&file.display().to_string(), me) {
            return vec![line];
        }
    }
    settings_findings(vars, bash, load)
}

/// Steps 2 and 3 of the module's list, with no file's owner judged: what
/// `cargo xtask config-check` holds an instance directory against.
pub(crate) fn settings_findings(
    mut vars: Vars,
    bash: &str,
    load: impl FnOnce(&mut Vars) -> Result<(), String>,
) -> Vec<String> {
    let dir = settings::instance_dir(&vars);
    let config = Folder::of_home(Path::new(&vars.text("HOME")));
    if let Err(line) = load(&mut vars) {
        return settings::refused(line, &dir, &config, &vars, bash);
    }
    if let Some(line) = settings::instance_refusal(&vars) {
        return vec![line];
    }
    model_findings(&dir, &vars)
}

/// Why another account could write `file`, or None. A file that is not there
/// is not judged.
pub(crate) fn not_ours(file: &str, me: &Me) -> Option<String> {
    fs::symlink_metadata(file).ok()?;
    // A symlink is judged by the file it points at; one that points nowhere
    // has no owner that is this account.
    let (mode, owner, group) = match fs::metadata(file) {
        Ok(meta) => (meta.mode() & 0o7777, Some(meta.uid()), Some(meta.gid())),
        Err(_) => (0, None, None),
    };
    if owner.is_none() || owner != me.uid {
        Some(format!("tehas: {file} is not owned by {}", me.name))
    } else if mode & 0o002 != 0 {
        Some(format!("tehas: {file} is writable by everyone (chmod o-w)"))
    } else if mode & 0o020 != 0 && (group.is_none() || group != me.gid) {
        Some(format!(
            "tehas: {file} is writable by another group (chmod g-w)"
        ))
    } else {
        None
    }
}

/// The findings about `<dir>/models.json`, with the settings loaded in `vars`.
fn model_findings(dir: &Folder, vars: &Vars) -> Vec<String> {
    let file = dir.file(kept::MODELS).display().to_string();
    let Ok(bytes) = fs::read(&file) else {
        return vec![format!(
            "tehas: no models.json in {}",
            dir.bare_path().display()
        )];
    };
    // jq -e . also refuses a file that is only null or false.
    let json = match serde_json::from_slice::<Value>(&bytes) {
        Ok(json) if !matches!(json, Value::Null | Value::Bool(false)) => json,
        _ => return vec![format!("tehas: {file} is not valid JSON")],
    };
    let mut found: Vec<String> = models::used_from(|name| vars.text(name))
        .into_iter()
        .filter(|(provider, model)| !lists(&json, provider, model))
        .map(|(provider, model)| {
            let said = |word: &str, kind, value: &str| {
                let said = models::said(kind, value, |name| vars.text(name));
                if said == value {
                    format!("{word} {value}")
                } else {
                    said
                }
            };
            format!(
                "tehas: models.json does not list {} under {}",
                said("model", models::Kind::Model, &model),
                said("provider", models::Kind::Provider, &provider)
            )
        })
        .collect();
    // A token is named, never written: models.json is in a repository.
    let set = |name: &str| !vars.text(name).is_empty();
    if let Err(why) = models::keys_ok(&json, &file, set) {
        found.push(format!("tehas: {why}"));
    }
    // Pi takes the product's model only where it trusts every project.
    if !cycles_read_the_product_settings(&dir.file(kept::PI_SETTINGS)) {
        return found;
    }
    const FILE: &str = ".pi/settings.json";
    if let Some((provider, model)) = committed(vars, FILE).as_deref().and_then(session_model) {
        if !lists(&json, &provider, &model) {
            found.push(format!(
                "tehas: models.json does not list the product's session model {provider}/{model} (from {FILE} in {})",
                vars.text("TEHAS_WORK_REPO")
            ));
        }
    }
    found
}

/// A file of the product as a cycle has it: on the branch that cycles start from,
/// as the checkout last fetched it. None where it is not there.
fn committed(vars: &Vars, file: &str) -> Option<String> {
    let checkout = vars.text("TEHAS_WORK_REPO");
    let (set, instance) = (vars.text("TEHAS_BRANCH"), vars.text("TEHAS_INSTANCE_DIR"));
    let branch = tehas_core::settings::branch_at(&set, &checkout, &instance).ok()?;
    let blob = format!("refs/remotes/origin/{branch}:{file}");
    let dir = Path::new(&checkout);
    if !dir.join(".git").is_dir() {
        return None;
    }
    let ran = git_call::run(dir, &["show", &blob], Duration::from_secs(30));
    ran.ok().then_some(ran.out)
}

/// The warning where the product asks that its cycles merge and the instance
/// says nothing of it: until 2.4 the product's word was enough. A line that
/// turns the setting off is an answer, and draws none.
fn merge_not_allowed(vars: &Vars) -> Option<String> {
    let instance = settings::instance_dir(vars).file(kept::INSTANCE_ENV);
    let set = fs::read_to_string(&instance)
        .ok()
        .and_then(|text| super::carry::setting_line(&text, CYCLE_MERGE));
    let silent = set.is_none() && vars.text(CYCLE_MERGE) != "1";
    (silent && asks_for_merges(&committed(vars, WORK_FILE)?)).then(|| {
        format!(
            "{WORK_FILE} in {} says \"autoMerge\": true, and this factory's cycles do not merge without {CYCLE_MERGE}=1 in {}: their pull requests wait for a person",
            vars.text("TEHAS_WORK_REPO"),
            instance.display()
        )
    })
}

/// Whether the provider's models hold one with this id.
fn lists(json: &Value, provider: &str, model: &str) -> bool {
    json.get("providers")
        .and_then(|p| p.get(provider))
        .and_then(|p| p.get("models"))
        .and_then(Value::as_array)
        .is_some_and(|list| {
            list.iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(model))
        })
}

/// The defaultProvider and defaultModel a Pi settings file names, None when it
/// cannot be read or names neither.
fn session_model(text: &str) -> Option<(String, String)> {
    let json: Value = serde_json::from_str(text).ok()?;
    let word = |key: &str| {
        json.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let (provider, model) = (word("defaultProvider"), word("defaultModel"));
    (!provider.is_empty() || !model.is_empty()).then_some((provider, model))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{dir, Dir};
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use tehas_core::settings::renamed;

    const MODELS: &str = r#"{"providers": {"p": {"apiKey": "unused",
        "models": [{"id": "m"}, {"id": "session"}]}}}"#;

    fn me() -> Me {
        Me {
            uid: account::uid(),
            gid: account::gid(),
            name: account::name(),
        }
    }

    // An instance directory with these files, each mode 600, and the
    // variables that name it.
    fn instance(files: &[(&str, &str)]) -> (Dir, Vars) {
        let d = dir("findings");
        let inst = d.0.join("instance");
        fs::create_dir(&inst).unwrap();
        fs::set_permissions(&inst, fs::Permissions::from_mode(0o700)).unwrap();
        for (name, text) in files {
            let path = inst.join(name);
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        }
        let vars = vars(&[
            ("TEHAS_INSTANCE_DIR", inst.to_str().unwrap()),
            ("HOME", d.0.path().to_str().unwrap()),
        ]);
        (d, vars)
    }

    fn vars(list: &[(&str, &str)]) -> Vars {
        Vars::new(
            list.iter()
                .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec())),
        )
    }

    // The settings an instance has to set, with the agents on p/m.
    const MINIMAL: [(&str, &str); 4] = [
        ("TEHAS_REPO", "acme/widget"),
        ("TEHAS_ALLOWED_LABELERS", "alice"),
        ("PI_ENSEMBLE_SUBAGENT_PROVIDER", "p"),
        ("PI_ENSEMBLE_SUBAGENT_MODEL", "m"),
    ];

    // A load that sets MINIMAL, then these, and succeeds.
    fn loads(set: &[(&str, &str)]) -> impl FnOnce(&mut Vars) -> Result<(), String> {
        let set: Vec<(String, String)> = MINIMAL
            .iter()
            .chain(set)
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |vars: &mut Vars| {
            for (k, v) in set {
                vars.set(&k, v);
            }
            Ok(())
        }
    }

    fn mode(d: &Dir, name: &str, mode: u32) {
        let path = d.0.join("instance").join(name);
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn inst(d: &Dir) -> String {
        d.0.join("instance").to_str().unwrap().to_string()
    }

    #[test]
    fn settings_anyone_can_write_are_refused_before_they_are_loaded() {
        let (d, vars) = instance(&[("instance.env", ""), ("models.json", MODELS)]);
        mode(&d, "instance.env", 0o666);
        let found = findings(vars, &me(), "bash", |_| panic!("the file was loaded"));
        assert_eq!(
            found,
            [format!(
                "tehas: {}/instance.env is writable by everyone (chmod o-w)",
                inst(&d)
            )]
        );
    }

    #[test]
    fn the_hosts_own_settings_files_are_judged_too() {
        for name in ["env", "instance-dir"] {
            let (d, vars) = instance(&[("instance.env", ""), ("models.json", MODELS)]);
            let config = d.0.join(".config/tehas");
            fs::create_dir_all(&config).unwrap();
            let file = config.join(name);
            fs::write(&file, "").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o622)).unwrap();
            let found = findings(vars, &me(), "bash", |_| panic!("the file was loaded"));
            assert_eq!(
                found,
                [format!(
                    "tehas: {} is writable by everyone (chmod o-w)",
                    file.display()
                )]
            );
        }
    }

    #[test]
    fn a_group_may_write_them_only_when_it_is_the_accounts_own() {
        let (d, vars) = instance(&[("sandbox.Dockerfile", "FROM x")]);
        mode(&d, "sandbox.Dockerfile", 0o660);
        let mut other = me();
        other.gid = other.gid.map(|g| g + 1);
        let line = format!(
            "tehas: {}/sandbox.Dockerfile is writable by another group (chmod g-w)",
            inst(&d)
        );
        let said = findings(vars, &other, "bash", |_| Err("loaded".into()));
        assert_eq!(said, [line]);
        let (d, vars) = instance(&[("sandbox.Dockerfile", "FROM x")]);
        mode(&d, "sandbox.Dockerfile", 0o660);
        assert_eq!(
            findings(vars, &me(), "bash", |_| Err("loaded".into())),
            ["loaded"]
        );
    }

    #[test]
    fn a_directory_of_another_account_is_named_with_this_one() {
        let (d, vars) = instance(&[]);
        let mut other = me();
        other.uid = other.uid.map(|u| u + 1);
        other.name = "tehas".into();
        assert_eq!(
            findings(vars, &other, "bash", |_| Err("loaded".into())),
            [format!("tehas: {} is not owned by tehas", inst(&d))]
        );
    }

    #[test]
    fn a_symlink_is_judged_by_the_file_it_points_at() {
        let (d, vars) = instance(&[]);
        let real = d.0.join("real.env");
        fs::write(&real, "").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&real, d.0.join("instance/instance.env")).unwrap();
        assert_eq!(
            findings(vars, &me(), "bash", |_| Err("loaded".into())),
            ["loaded"]
        );
        // One that points nowhere is no file of this account.
        let (d, vars) = instance(&[]);
        symlink(d.0.join("gone"), d.0.join("instance/instance.env")).unwrap();
        assert_eq!(
            findings(vars, &me(), "bash", |_| Err("loaded".into())),
            [format!(
                "tehas: {}/instance.env is not owned by {}",
                inst(&d),
                me().name
            )]
        );
    }

    #[test]
    fn a_load_that_is_refused_is_the_one_finding() {
        let (_d, vars) = instance(&[("models.json", "not json")]);
        let said = findings(vars, &me(), "bash", |_| {
            Err("tehas: no instance.env in /x".into())
        });
        assert_eq!(said, ["tehas: no instance.env in /x"]);
    }

    #[test]
    fn every_renamed_setting_of_a_0_30_instance_is_listed_at_once() {
        // A 0.30 instance with three lines tehas 1.0 renamed or removed, one
        // that loads quietly, and one in the host's credential file: the load
        // names the first, and the findings list all four that do not.
        let (d, vars) = instance(&[
            (
                "instance.env",
                "TEHAS_REPO=acme/widget\nTEHAS_TICKET_CONCURRENCY=3\nTEHAS_EASY_MERGE=0\nexport TEHAS_OWNER=alice\nTEHAS_CYCLE_CPUS=4\n",
            ),
            ("models.json", MODELS),
        ]);
        let config = d.0.join(".config/tehas");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("env"), "TEHAS_INDUSTRY_VERSION=v0.9.0\n").unwrap();
        let file = format!("{}/instance.env", inst(&d));
        let first = renamed::rows()
            .into_iter()
            .find(|r| r.old == "TEHAS_TICKET_CONCURRENCY")
            .unwrap();
        let line = format!("{} (see {file})", first.why());
        let said = findings(vars, &me(), "bash", |_| Err(format!("tehas: {line}")));
        let names: Vec<&str> = said
            .iter()
            .map(|l| l.trim_start_matches("tehas: ").split(' ').next().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "TEHAS_CYCLE_CPUS",
                "TEHAS_TICKET_CONCURRENCY",
                "TEHAS_OWNER",
            ],
            "{said:?}"
        );
        assert!(said.contains(&format!("tehas: {line}")), "{said:?}");
        assert!(said[0].contains("auto sizing is removed"), "{said:?}");
        assert!(said[1].contains("renamed it TEHAS_MAX_CYCLES"), "{said:?}");
        assert!(
            !said.iter().any(|l| l.contains("TEHAS_INDUSTRY_VERSION")),
            "{said:?}"
        );
        // A load refused for another reason is said first, then the rows.
        let (_d, vars) = instance(&[
            ("instance.env", "TEHAS_BOT_LOGIN=acme[bot]\n"),
            ("models.json", MODELS),
        ]);
        let said = findings(vars, &me(), "bash", |_| Err("tehas: other".into()));
        assert_eq!(said.len(), 2, "{said:?}");
        assert_eq!(said[0], "tehas: other");
        assert!(said[1].starts_with("tehas: TEHAS_BOT_LOGIN is no longer read: "));
    }

    #[test]
    fn every_line_of_a_building_feature_is_listed_at_once() {
        // The load names the switch, and the findings name its setting too.
        let (d, vars) = instance(&[
            (
                "instance.env",
                "TEHAS_REPO=acme/widget\nTEHAS_REMOTE_RUNNER=on\nTEHAS_REMOTE_ROOM=2\n",
            ),
            ("models.json", MODELS),
        ]);
        let file = format!("{}/instance.env", inst(&d));
        let line = format!("tehas: TEHAS_REMOTE_RUNNER is on and remote-runner is still being built in this release: set it to off or take the line out (see {file})");
        let said = findings(vars, &me(), "bash", |_| Err(line.clone()));
        assert_eq!(
            said,
            [
                line.clone(),
                format!("tehas: TEHAS_REMOTE_ROOM is set and remote-runner is still being built in this release: take the line out (see {file})"),
            ]
        );
    }

    #[test]
    fn the_lifted_plugins_switch_and_its_settings_are_listed_by_nothing() {
        let (_d, vars) = instance(&[
            (
                "instance.env",
                "TEHAS_REPO=acme/widget\nTEHAS_PLUGIN=on\nTEHAS_PLUGINS_MAX=5\n",
            ),
            ("models.json", MODELS),
        ]);
        // The hold is lifted: the load takes these lines and the update
        // has nothing to list.
        let said = findings(vars, &me(), "bash", loads(&[]));
        assert_eq!(said, Vec::<String>::new(), "{said:?}");
    }

    #[test]
    fn a_required_setting_that_is_not_set_is_the_one_finding() {
        let (_d, vars) = instance(&[("models.json", "not json")]);
        // The load leaves TEHAS_REPO out.
        let said = findings(vars, &me(), "bash", |vars: &mut Vars| {
            loads(&[])(vars)?;
            vars.unset(b"TEHAS_REPO");
            Ok(())
        });
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("tehas: TEHAS_REPO is not set (see "),
            "{said:?}"
        );
    }

    #[test]
    fn a_pi_rukas_this_release_cannot_build_on_is_the_one_finding() {
        for (follow, stops) in [
            ("release", true),
            ("release:4", true),
            ("release:1", true),
            ("release:1.0", true),
            ("release:2", false),
            ("branch:main", false),
        ] {
            let (_d, vars) = instance(&[("models.json", MODELS)]);
            let said = findings(vars, &me(), "bash", loads(&[("PI_RUKAS_FOLLOW", follow)]));
            assert_eq!(said.len(), usize::from(stops), "{follow}: {said:?}");
            let line = format!("tehas: PI_RUKAS_FOLLOW={follow} follows ");
            assert!(said.iter().all(|l| l.starts_with(&line)), "{said:?}");
        }
    }

    #[test]
    fn a_models_json_that_is_missing_or_no_json_is_named() {
        let (d, vars) = instance(&[]);
        assert_eq!(
            findings(vars, &me(), "bash", loads(&[])),
            [format!("tehas: no models.json in {}", inst(&d))]
        );
        for text in ["{", "", "null", "false"] {
            let (d, vars) = instance(&[("models.json", text)]);
            assert_eq!(
                findings(vars, &me(), "bash", loads(&[])),
                [format!("tehas: {}/models.json is not valid JSON", inst(&d))],
                "{text:?}"
            );
        }
    }

    #[test]
    fn every_model_the_agents_use_is_listed_under_its_provider() {
        let (_d, vars) = instance(&[("models.json", MODELS)]);
        assert!(findings(vars, &me(), "bash", loads(&[])).is_empty());
        let (_d, vars) = instance(&[("models.json", MODELS)]);
        let set = &[
            ("PI_ENSEMBLE_SUBAGENT_MODEL", "other"),
            ("PI_ENSEMBLE_PROVIDER_OPS", "q"),
            ("PI_ENSEMBLE_MODEL_OPS", "m"),
        ];
        assert_eq!(
            findings(vars, &me(), "bash", loads(set)),
            [
                "tehas: models.json does not list model other under provider p",
                "tehas: models.json does not list model m under provider q",
            ]
        );
        let (_d, vars) = instance(&[("models.json", MODELS)]);
        let long = &[("PI_ENSEMBLE_SUBAGENT_MODEL", "hunter2hunter")];
        assert_eq!(
            findings(vars, &me(), "bash", loads(long)),
            ["tehas: models.json does not list the model of PI_ENSEMBLE_SUBAGENT_MODEL under provider p"]
        );
    }

    #[test]
    fn a_key_is_a_word_or_a_token_that_is_set() {
        let text =
            r#"{"providers": {"p": {"apiKey": "$TEHAS_MODEL_KEY_A", "models": [{"id": "m"}]}}}"#;
        let (_d, vars) = instance(&[("models.json", text)]);
        assert_eq!(
            findings(vars, &me(), "bash", loads(&[])),
            ["tehas: models.json names TEHAS_MODEL_KEY_A and it is not set: put it in ~/.config/tehas/env"]
        );
        let (_d, vars) = instance(&[("models.json", text)]);
        assert!(findings(vars, &me(), "bash", loads(&[("TEHAS_MODEL_KEY_A", "k")])).is_empty());
        let text = r#"{"providers": {"p": {"apiKey": "$(cat x)", "models": [{"id": "m"}]}}}"#;
        let (_d, vars) = instance(&[("models.json", text)]);
        let said = findings(vars, &me(), "bash", loads(&[]));
        assert_eq!(said.len(), 1);
        assert!(
            said[0].starts_with("tehas: models.json: provider p has an apiKey"),
            "{said:?}"
        );
    }

    /// What `product` holds as the tip of the default branch.
    fn commit(product: &Path) {
        commit_as(product, "main");
    }

    /// The same of the branch `name`.
    fn commit_as(product: &Path, name: &str) {
        let git = |words: &[&str]| {
            let mut git = tehas_core::testing::git();
            git.arg("-C").arg(product).args(words);
            assert!(git.output().unwrap().status.success(), "git {words:?}");
        };
        git(&["init", "-q"]);
        git(&["add", "-A"]);
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        git(&[&who[..], &["commit", "-q", "--allow-empty", "-m", "x"]].concat());
        let tip = format!("refs/remotes/origin/{name}");
        git(&["update-ref", &tip, "HEAD"]);
        let default = "refs/remotes/origin/main";
        git(&["symbolic-ref", "refs/remotes/origin/HEAD", default]);
    }

    /// With TEHAS_BRANCH set, that branch is asked and not the default one.
    #[test]
    fn the_warning_on_merges_goes_by_the_branch_that_cycles_start_from() {
        let (d, mut vars) = instance(&[]);
        let product = d.0.join("product");
        fs::create_dir_all(product.join(".pi")).unwrap();
        vars.set("TEHAS_WORK_REPO", product.to_str().unwrap().to_string());
        let says = |text: &str, branch: &str| {
            fs::write(product.join(".pi/work.json"), text).unwrap();
            commit_as(&product, branch);
        };
        says("{}", "main");
        says(r#"{"version": 1, "autoMerge": true}"#, "release");
        for (branch, warns) in [("", false), ("release", true), ("gone", false)] {
            vars.set("TEHAS_BRANCH", branch.to_string());
            assert_eq!(merge_not_allowed(&vars).is_some(), warns, "{branch}");
        }
    }

    /// An instance updated from 2.3, whose product merged by its own word.
    #[test]
    fn a_product_that_merged_by_its_word_alone_is_warned_of_until_the_instance_says() {
        const ASKS: &str = r#"{"version": 1, "autoMerge": true}"#;
        for (env, work, warns) in [
            ("", Some(ASKS), true),
            ("# TEHAS_CYCLE_MERGE=1\n", Some(ASKS), true),
            ("TEHAS_CYCLE_MERGE=on\n", Some(ASKS), false),
            ("export TEHAS_CYCLE_MERGE=off\n", Some(ASKS), false),
            ("", Some(r#"{"version": 1, "autoMerge": "true"}"#), false),
            ("", Some("not json"), false),
            ("", None, false),
        ] {
            let (d, mut vars) = instance(&[("instance.env", env)]);
            let product = d.0.join("product");
            fs::create_dir_all(product.join(".pi")).unwrap();
            if let Some(text) = work {
                fs::write(product.join(".pi/work.json"), text).unwrap();
            }
            commit(&product);
            // What the checkout itself holds decides nothing.
            fs::write(
                product.join(".pi/work.json"),
                if warns { "{}" } else { ASKS },
            )
            .unwrap();
            vars.set("TEHAS_WORK_REPO", product.to_str().unwrap().to_string());
            vars.set("TEHAS_CYCLE_MERGE", "0".to_string());
            let said = merge_not_allowed(&vars);
            assert_eq!(said.is_some(), warns, "{env:?} {work:?}: {said:?}");
            if let Some(line) = said {
                assert!(line.contains("TEHAS_CYCLE_MERGE=1 in "), "{line}");
            }
        }
    }

    #[test]
    fn the_products_session_model_is_listed_too_where_pi_trusts_every_project() {
        for (own, held) in [
            (r#"{"defaultProjectTrust": "always"}"#, true),
            (r#"{"defaultProjectTrust": "ask"}"#, false),
            ("{}", false),
            ("not json", false),
        ] {
            the_products_session_model(own, held);
        }
    }

    /// Whether a model that models.json does not list is a finding, with `own`
    /// as the instance's settings of Pi.
    fn the_products_session_model(own: &str, held: bool) {
        let (d, mut vars) = instance(&[("models.json", MODELS), ("settings.json", own)]);
        let repo = d.0.join("repo");
        fs::create_dir_all(repo.join(".pi")).unwrap();
        let repo = repo.to_str().unwrap().to_string();
        vars.set("TEHAS_WORK_REPO", repo.as_str());
        let settings = format!("{repo}/.pi/settings.json");
        let from = format!(".pi/settings.json in {repo}");
        let with = |text: &str, vars: Vars| {
            fs::write(&settings, text).unwrap();
            commit(Path::new(&repo));
            findings(vars, &me(), "bash", loads(&[]))
        };
        assert!(with(
            r#"{"defaultProvider": "p", "defaultModel": "session"}"#,
            vars.clone()
        )
        .is_empty());
        assert!(with(r#"{"theme": "dark"}"#, vars.clone()).is_empty());
        assert!(with("not json", vars.clone()).is_empty());
        let finding = format!(
            "tehas: models.json does not list the product's session model p/gone (from {from})"
        );
        assert_eq!(
            with(r#"{"defaultProvider": "p", "defaultModel": "gone"}"#, vars),
            if held { vec![finding] } else { Vec::new() },
            "{own}"
        );
    }
}
