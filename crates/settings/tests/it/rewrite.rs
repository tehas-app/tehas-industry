//! `industry upgrade`'s rewrite of a 1.0.x tree to the 2.0 form, through
//! `rewrite`, `rewritten_copy`, `Rewrite::move_app_id` and `unused_secrets`.
//! tests/fixtures/unused-secrets holds a layer of secrets and the names unset
//! from it. tests/fixtures/app-id holds 1.0.x cases of the app's ID: an
//! industry.toml and the layers 1.0 read the ID from. The rewrite of each
//! file, on the fixtures in tests/fixtures/rewrite, is tested in
//! src/rewrite.rs.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A loadable 1.0.x tree holding every key the rewrite takes out.
fn old_tree() -> testing::TestDir {
    let dir = testing::TestDir::new("settings-rewrite");
    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "industry.toml",
        "[github]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n\n\
         [pool.main]\nceiling = 1\n\n[size.small]\ncpus = 2\nmemory_gib = 4\nconcurrency = 1\n\n\
         [disk]\npause_above = 92\npause_undo = 87\n",
    );
    write(
        "factories/acme-web/factory.toml",
        "tag = \"v1.0.0\"\npool = \"main\"\nsize = \"small\"\n",
    );
    write(
        "factories/acme-web/instance.env",
        "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ENERGY=on\nTEHAS_ALLOWED_LABELERS=\"alice\"\n",
    );
    write(
        "factories/acme-web/models.json",
        r#"{"providers":{"local":{"baseUrl":"https://models.example.org/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#,
    );
    dir
}

/// `old_tree` without its `[disk]` keys, which 2.0 refuses as unknown, so
/// a test of another key sees the loader refuse that one.
fn without_pause_keys(dir: &Path) {
    let industry = dir.join("industry.toml");
    let text = read(&industry).replace("\n[disk]\npause_above = 92\npause_undo = 87\n", "");
    std::fs::write(industry, text).unwrap();
}

/// 1.0 loaded `[disk] pause_*` with a note. 2.0 refuses the keys as
/// unknown, so the tree loads only once the rewrite has taken them out, and
/// then nothing of them is said.
#[test]
fn a_rewritten_tree_loads_and_says_nothing_of_the_old_keys() {
    let dir = old_tree();
    let refused = settings::load(&dir).unwrap_err().0.join("\n");
    assert!(refused.contains("pause_above"), "{refused}");
    let industry = dir.join("industry.toml");
    std::fs::set_permissions(&industry, std::fs::Permissions::from_mode(0o640)).unwrap();

    let rewrite = settings::rewrite(&dir).unwrap();
    assert_eq!(rewrite.factories(), ["acme-web".to_owned()]);
    assert_eq!(
        rewrite.files(),
        ["industry.toml", "factories/acme-web/instance.env"]
    );
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    assert_eq!(said.len(), 3, "{said:#?}");
    assert!(said[0].starts_with("industry.toml: [disk] pause_above dropped"));
    assert!(said[1].starts_with("industry.toml: [disk] pause_undo dropped"));
    assert!(said[2].starts_with("factories/acme-web/instance.env: TEHAS_ENERGY dropped"));
    rewrite.write().unwrap();
    assert_eq!(
        read(&dir.join("factories/acme-web/instance.env")),
        "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n"
    );

    let after = settings::load(&dir).unwrap();
    assert!(
        after.notes.iter().all(|n| !n.contains("pause_")),
        "{:#?}",
        after.notes
    );
    let mode = std::fs::metadata(&industry).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640, "the mode is kept");
    assert!(settings::rewrite(&dir).unwrap().changes.is_empty());
}

#[test]
fn a_tree_that_loads_as_it_is_is_left_as_it_is() {
    let dir = old_tree();
    let industry = read(&dir.join("industry.toml"))
        .replace("\n[disk]\npause_above = 92\npause_undo = 87\n", "");
    std::fs::write(dir.join("industry.toml"), &industry).unwrap();
    let env = dir.join("factories/acme-web/instance.env");
    std::fs::write(&env, read(&env).replace("TEHAS_ENERGY=on\n", "")).unwrap();
    let rewrite = settings::rewrite(&dir).unwrap();
    assert!(rewrite.changes.is_empty(), "{:#?}", rewrite.changes);
    assert!(rewrite.files().is_empty());
    rewrite.write().unwrap();
    assert_eq!(read(&dir.join("industry.toml")), industry);
}

#[test]
fn a_file_it_cannot_read_stops_it_with_the_reason() {
    let dir = old_tree();
    std::fs::remove_file(dir.join("industry.toml")).unwrap();
    std::fs::create_dir(dir.join("industry.toml")).unwrap();
    let e = settings::rewrite(&dir).unwrap_err();
    assert!(e.starts_with("industry.toml: "), "{e}");

    let dir = old_tree();
    std::fs::write(dir.join("industry.toml"), "[disk\npause_above = 1\n").unwrap();
    let e = settings::rewrite(&dir).unwrap_err();
    assert!(e.starts_with("industry.toml: "), "{e}");
}

/// A factory.toml that is not TOML is left for the loader, as a missing one
/// is, so `industry settings check` keeps the loader's whole list.
#[test]
fn a_factory_toml_that_is_not_toml_is_left_for_the_loader() {
    let dir = old_tree();
    let broken = "tag = \"v1.0.0\"\n[workshop\nretract_links = false\n";
    std::fs::write(dir.join("factories/acme-web/factory.toml"), broken).unwrap();
    let rewrite = settings::rewrite(&dir).unwrap();
    assert!(
        !rewrite.files().contains(&"factories/acme-web/factory.toml"),
        "{:#?}",
        rewrite.files()
    );
    rewrite.write().unwrap();
    assert_eq!(read(&dir.join("factories/acme-web/factory.toml")), broken);
    assert!(settings::load(&dir).is_err());
}

#[test]
fn the_factories_are_the_loaders_factories() {
    // The rewrite reads factories/ as the loader does, so a name the loader
    // refuses stops it too, before the upgrade touches a layer.
    let dir = old_tree();
    std::fs::create_dir_all(dir.join("factories/Not-A-Name")).unwrap();
    let e = settings::rewrite(&dir).unwrap_err();
    assert!(
        e.contains("factories/Not-A-Name: not a project name"),
        "{e}"
    );
    assert!(settings::load(&dir).is_err());

    let dir = old_tree();
    std::fs::write(dir.join("factories/notes"), "a file\n").unwrap();
    let e = settings::rewrite(&dir).unwrap_err();
    assert!(e.contains("factories/notes: not a directory"), "{e}");
}

#[test]
fn a_rewritten_copy_leaves_the_tree_as_it_was() {
    let dir = old_tree();
    let industry = read(&dir.join("industry.toml"));
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let scratch = testing::TestDir::new("settings-rewrite-copy");
    let copy = scratch.join("copy");
    let changes = settings::rewritten_copy(&dir, &copy).unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(read(&dir.join("industry.toml")), industry);
    assert!(!read(&copy.join("industry.toml")).contains("pause_"));
    let env = "factories/acme-web/instance.env";
    assert!(read(&dir.join(env)).contains("TEHAS_ENERGY=on"));
    assert!(!read(&copy.join(env)).contains("TEHAS_ENERGY"));
    assert!(!copy.join(".git").exists());
    assert!(settings::load(&copy).is_ok());
    assert!(settings::is_instance(&copy));
    assert!(!settings::is_instance(&copy.join("factories")));
    let e = settings::rewritten_copy(&dir, &dir.join("inside")).unwrap_err();
    assert!(e.contains("is inside the settings"), "{e}");
}

#[test]
fn the_cycle_token_is_unset() {
    let names = |text: &str| -> Vec<String> {
        settings::unused_secrets(text)
            .into_iter()
            .map(|(n, _)| n)
            .collect()
    };
    assert_eq!(names("A=1\nGH_CYCLE_TOKEN=old\nB=2\n"), ["GH_CYCLE_TOKEN"]);
    assert_eq!(names("export GH_CYCLE_TOKEN='old'\n"), ["GH_CYCLE_TOKEN"]);
    assert!(names("# GH_CYCLE_TOKEN=old\nGH_TOKEN_X=1\n").is_empty());
    let (_, why) = &settings::unused_secrets("GH_CYCLE_TOKEN=x\n")[0];
    assert!(why.starts_with("GH_CYCLE_TOKEN unset: "), "{why}");
}

/// A secret under the workshop's names before the renames is unset in any
/// layer, so no 2.0 host holds one.
#[test]
fn a_secret_under_an_old_workshop_name_is_unset() {
    let names = |text: &str| -> Vec<String> {
        settings::unused_secrets(text)
            .into_iter()
            .map(|(n, _)| n)
            .collect()
    };
    assert_eq!(
        names(
            "INDUSTRY_FOREMAN_APP_KEY=a\nINDUSTRY_WORKSHOP_GATE_KEY=b\nINDUSTRY_CHAT_APP_KEY=c\n"
        ),
        ["INDUSTRY_FOREMAN_APP_KEY", "INDUSTRY_CHAT_APP_KEY"]
    );
    assert_eq!(
        names("INDUSTRY_FOREMAN_SENDER_WORK_SESSION=a\nGH_CYCLE_TOKEN=b\n"),
        ["INDUSTRY_FOREMAN_SENDER_WORK_SESSION", "GH_CYCLE_TOKEN"]
    );
    // Only the old names: not the bare prefix, nor a name that ends in one.
    for kept in [
        "INDUSTRY_FOREMAN_=a\n",
        "INDUSTRY_CHAT=a\n",
        "INDUSTRY_WORKSHOP_GATE_KEY=a\n",
        "MY_INDUSTRY_CHAT_KEY=a\n",
        "# INDUSTRY_CHAT_APP_KEY=a\n",
    ] {
        assert!(names(kept).is_empty(), "{kept}");
    }
    let (_, why) = &settings::unused_secrets("INDUSTRY_CHAT_APP_KEY=x\n")[0];
    assert!(
        why.starts_with("INDUSTRY_CHAT_APP_KEY unset: the workshop's name before the renames"),
        "{why}"
    );
}

/// 1.0 refused a `TEHAS_FIXER_` setting only in a factory millwright decides
/// for, so another factory's instance.env may hold one: the tree loads once
/// rewritten, and the rewrite takes it out with the file's mode kept.
#[test]
fn an_old_millwright_name_in_a_factory_is_dropped() {
    let dir = old_tree();
    let env = dir.join("factories/acme-web/instance.env");
    let text = format!("{}TEHAS_FIXER_LOGIN=acme-millwright\n", read(&env));
    std::fs::write(&env, &text).unwrap();
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();

    let rewrite = settings::rewrite(&dir).unwrap();
    assert_eq!(
        rewrite.files(),
        ["industry.toml", "factories/acme-web/instance.env"]
    );
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    assert_eq!(
        said.last().unwrap(),
        "factories/acme-web/instance.env: TEHAS_FIXER_LOGIN dropped: millwright's name \
         before the rename, which nothing reads"
    );
    rewrite.write().unwrap();
    let after = read(&env);
    assert!(!after.contains("TEHAS_FIXER_LOGIN"), "{after}");
    assert!(after.starts_with("TEHAS_REPO=acme/web\n"), "{after}");
    let mode = std::fs::metadata(&env).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "the mode is kept");
    assert!(settings::load(&dir).is_ok());
    assert!(settings::rewrite(&dir).unwrap().changes.is_empty());
}

/// The per-role apps' secrets and millwright's token: 1.0 refused each at
/// upgrade only in the shared layer, and `industry secrets set` took one,
/// so a 1.0.x layer may still hold one. GH_TOKEN stays refused, not unset.
#[test]
fn the_per_role_apps_secrets_are_unset() {
    let case =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unused-secrets/role-apps");
    let layer = read(&case.join("layer.env"));
    let unset = settings::unused_secrets(&layer);
    let names: Vec<&str> = unset.iter().map(|(n, _)| n.as_str()).collect();
    let want = read(&case.join("unset.txt"));
    assert_eq!(names, want.lines().collect::<Vec<_>>());
    for (name, why) in &unset {
        assert_eq!(
            why,
            &format!(
                "{name} unset: industry acts as the one app in [github], and 2.0 does not read it"
            )
        );
    }
    assert!(!layer.is_empty() && unset.iter().all(|(_, why)| !why.contains("b2xk")));
}

/// Industry's own MCP server's caller key: an operator set it by hand for
/// `[mcp]`, which 1.0 accepted, so a 1.0.x layer may hold it.
#[test]
fn the_mcp_caller_key_is_unset() {
    let case =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unused-secrets/mcp-caller");
    let layer = read(&case.join("layer.env"));
    let unset = settings::unused_secrets(&layer);
    let names: Vec<&str> = unset.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        read(&case.join("unset.txt")).lines().collect::<Vec<_>>()
    );
    assert_eq!(
        unset[0].1,
        "INDUSTRY_GATEWAY_KEY_MCP_CALLER unset: the caller key of industry's own MCP server, \
         which 2.0 removes"
    );
}

/// 1.0 loaded `[mcp]`; 2.0 knows no such table, so the tree loads only
/// once the rewrite has taken it out.
#[test]
fn a_tree_with_the_mcp_table_loads_once_rewritten() {
    let dir = old_tree();
    without_pause_keys(&dir);
    let industry = dir.join("industry.toml");
    let text = format!(
        "{}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = [\"acme-web\"]\n",
        read(&industry)
    );
    std::fs::write(&industry, text).unwrap();
    let refused = settings::load(&dir).unwrap_err().0.join("\n");
    assert!(refused.contains("mcp"), "{refused}");

    let rewrite = settings::rewrite(&dir).unwrap();
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    assert!(
        said.iter()
            .any(|c| c.starts_with("industry.toml: [mcp] dropped: ")),
        "{said:#?}"
    );
    rewrite.write().unwrap();
    assert!(!read(&industry).contains("[mcp]"));
    assert!(settings::load(&dir).is_ok());
}

/// An app's deploy token: 1.0 told an operator to set it by hand in the
/// app's own layer, so a 1.0.x layer may hold it.
#[test]
fn the_deploy_token_is_unset() {
    let case =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unused-secrets/deploy-token");
    let layer = read(&case.join("layer.env"));
    let unset = settings::unused_secrets(&layer);
    let names: Vec<&str> = unset.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        read(&case.join("unset.txt")).lines().collect::<Vec<_>>()
    );
    assert_eq!(
        unset[0].1,
        "INDUSTRY_DEPLOY_TOKEN unset: the deploy token of an app of [[app]], which 2.0 removes"
    );
}

/// 1.0 loaded `[[app]]`, each with its `schema_floor`, and a malformed one
/// with a note; 2.0 knows no such key, so the tree loads only once the
/// rewrite has taken every app out. Each app with a project name that is no
/// factory's is a layer the upgrade reads for its deploy token.
#[test]
fn a_tree_with_apps_loads_once_rewritten() {
    let dir = old_tree();
    without_pause_keys(&dir);
    let industry = dir.join("industry.toml");
    // billing and audit each name a layer 1.0 could read; acme-web is a
    // factory's name and industry one of industry's own, which 1.0 refused
    // as an app's, and the last has no name at all.
    let apps = [
        "name = \"billing\"\nrepo = \"acme/billing\"\nfactory = \"acme-web\"\nschema_floor = 3\n",
        "name = \"audit\"\nrepo = \"acme/audit\"\nfactory = \"acme-web\"\n",
        "name = \"acme-web\"\n",
        "name = \"industry\"\n",
        "repo = \"acme/nameless\"\n",
    ];
    let mut text = read(&industry);
    for app in apps {
        text.push_str(&format!("\n[[app]]\n{app}"));
    }
    std::fs::write(&industry, text).unwrap();
    let refused = settings::load(&dir).unwrap_err().0.join("\n");
    assert!(refused.contains("app"), "{refused}");

    let rewrite = settings::rewrite(&dir).unwrap();
    assert_eq!(rewrite.app_layers(), ["billing", "audit"]);
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    for app in ["app \"billing\"", "app \"audit\"", "an app without a name"] {
        assert!(
            said.iter()
                .any(|c| c.starts_with(&format!("industry.toml: [[app]] {app} dropped"))),
            "{app}: {said:#?}"
        );
    }
    rewrite.write().unwrap();
    let after = read(&industry);
    assert!(
        !after.contains("[[app]]") && !after.contains("schema_floor"),
        "{after}"
    );
    assert!(settings::load(&dir).is_ok());
    let again = settings::rewrite(&dir).unwrap();
    assert!(again.changes.is_empty() && again.app_layers().is_empty());
}

/// 1.0 loaded `app = []` as no apps; 2.0 refuses the key all the same, so
/// the rewrite drops it and says so, even when nothing else changes.
#[test]
fn an_empty_list_of_apps_loads_once_rewritten() {
    let dir = old_tree();
    let industry = dir.join("industry.toml");
    let text = read(&industry).replace("[disk]\npause_above = 92\npause_undo = 87\n", "");
    std::fs::write(&industry, format!("app = []\n\n{text}")).unwrap();
    assert!(settings::load(&dir).is_err());

    let rewrite = settings::rewrite(&dir).unwrap();
    assert!(rewrite.app_layers().is_empty());
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    assert!(
        said.iter()
            .any(|c| c.starts_with("industry.toml: [[app]] dropped: an empty list of apps")),
        "{said:#?}"
    );
    rewrite.write().unwrap();
    assert!(settings::load(&dir).is_ok());
}

/// A name `industry upgrade` unsets holds no live key: the upgrade would
/// delete it. The per-role apps' secrets, millwright's token, every secret
/// under the workshop's names before the renames, the MCP server's caller
/// key and an app's deploy token are each one.
#[test]
fn a_name_the_upgrade_unsets_is_named() {
    for unset in [
        "INDUSTRY_GITHUB_APP_INSTALLATION",
        "INDUSTRY_WORKSHOP_APP_KEY",
        "INDUSTRY_WORKSHOP_CLIENT_ID",
        "INDUSTRY_WORKSHOP_CLIENT_SECRET",
        "INDUSTRY_CONCIERGE_APP_KEY",
        "INDUSTRY_OAUTH_CLIENT_SECRET",
        "INDUSTRY_MILLWRIGHT_TOKEN",
        "INDUSTRY_FOREMAN_APP_KEY",
        "INDUSTRY_CHAT_ANYTHING",
        "INDUSTRY_GATEWAY_KEY_MCP_CALLER",
        "INDUSTRY_DEPLOY_TOKEN",
        "GH_CYCLE_TOKEN",
    ] {
        let line = format!("{unset}=x\n");
        assert_eq!(settings::unused_secrets(&line).len(), 1, "{unset}");
    }
    for kept in [
        "INDUSTRY_WORKSHOP_GATE_KEY",
        "INDUSTRY_CHAT",
        "INDUSTRY_MODEL_TOKEN_MAIN",
        "INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
    ] {
        assert!(
            settings::unused_secrets(&format!("{kept}=x\n")).is_empty(),
            "{kept}"
        );
    }
}

/// A loadable tree with `industry` as its industry.toml and one factory that
/// holds nothing the rewrite takes out.
fn tree_with(industry: &str) -> testing::TestDir {
    let dir = testing::TestDir::new("settings-app-id");
    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write("industry.toml", industry);
    write(
        "factories/acme-web/factory.toml",
        "tag = \"v1.0.0\"\npool = \"main\"\nsize = \"small\"\n",
    );
    write(
        "factories/acme-web/instance.env",
        "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n",
    );
    write(
        "factories/acme-web/models.json",
        r#"{"providers":{"local":{"baseUrl":"https://models.example.org/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#,
    );
    dir
}

/// Each 1.0.x case of the app's ID: only the secret, only the setting, both
/// equal, both different, and the cases 2.0 refuses. A case holds its
/// industry.toml, the layers 1.0 read the ID from (`industry.env` first,
/// then the others in name order), and either `refused.txt` or `said.txt`
/// (the changes, then each layer's unset line), `id.txt` (the ID 2.0 acts
/// as once rewritten, which is the one 1.0 acted as) and, when industry.toml
/// changes, `after.toml`.
#[test]
fn the_app_id_moves_into_github_as_1_0_chose_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app-id");
    let mut cases: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    cases.sort();
    assert_eq!(cases.len(), 7, "{cases:#?}");
    for case in cases {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let before = read(&case.join("industry.toml"));
        let dir = tree_with(&before);
        let mut others: Vec<String> = std::fs::read_dir(&case)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|f| f.ends_with(".env") && f != "industry.env")
            .collect();
        others.sort();
        let layers: Vec<(String, String)> = std::iter::once("industry.env".to_owned())
            .chain(others)
            .map(|f| {
                let text = read(&case.join(&f));
                (f, text)
            })
            .collect();
        let mut rewrite = settings::rewrite(&dir).unwrap();
        let moved = rewrite.move_app_id(&layers);
        if case.join("refused.txt").is_file() {
            let e = moved.expect_err(&name);
            assert_eq!(e, read(&case.join("refused.txt")).trim_end(), "{name}");
            assert!(rewrite.files().is_empty(), "{name}: nothing changes");
            continue;
        }
        let (written, unset) = moved.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(unset.len(), layers.len(), "{name}");
        let mut said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
        for ((layer, _), u) in layers.iter().zip(&unset) {
            if let Some((secret, why)) = u {
                assert_eq!(secret, "INDUSTRY_GITHUB_APP_ID", "{name}");
                // unused_secrets lists the secret in that layer too.
                assert!(
                    settings::unused_secrets(&layers.iter().find(|l| &l.0 == layer).unwrap().1)
                        .iter()
                        .any(|(n, _)| n == secret),
                    "{name}: {layer}"
                );
                said.push(format!("{layer}: {why}"));
            }
        }
        let want: Vec<String> = read(&case.join("said.txt"))
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(said, want, "{name}");
        rewrite.write().unwrap();
        let after = read(&dir.join("industry.toml"));
        let want = if case.join("after.toml").is_file() {
            read(&case.join("after.toml"))
        } else {
            before.clone()
        };
        assert_eq!(after, want, "{name}");
        let s = settings::load(&dir).unwrap_or_else(|p| panic!("{name}: {p:?}"));
        let id: u64 = read(&case.join("id.txt")).trim().parse().unwrap();
        assert_eq!(settings::app_id(&s), Ok(id), "{name}");
        assert_eq!(written, Some(id), "{name}: as industry.toml writes it");
        // The 2.0 form is a fixed point: the secret gone, nothing moves.
        let mut again = settings::rewrite(&dir).unwrap();
        assert!(again.changes.is_empty(), "{name}");
        let empty: Vec<(String, String)> = layers
            .iter()
            .map(|(f, _)| (f.clone(), String::new()))
            .collect();
        let (again_id, unset) = again.move_app_id(&empty).unwrap();
        assert_eq!(again_id, Some(id), "{name}");
        assert!(unset.iter().all(Option::is_none), "{name}");
        assert!(again.files().is_empty(), "{name}");
    }
}

/// The upgrade's copy carries the moved ID: what this release loads and
/// the new release's check judges.
#[test]
fn the_copy_holds_the_moved_app_id() {
    let case = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app-id/only-secret");
    let dir = tree_with(&read(&case.join("industry.toml")));
    let mut rewrite = settings::rewrite(&dir).unwrap();
    let layers = [("industry.env".to_owned(), read(&case.join("industry.env")))];
    let (written, _) = rewrite.move_app_id(&layers).unwrap();
    assert_eq!(written, Some(5_452_597));
    let copy = testing::TestDir::new("settings-app-id-copy");
    let at = copy.join("tree");
    rewrite.copy_to(&dir, &at).unwrap();
    let s = settings::load(&at).unwrap();
    assert_eq!(settings::app_id(&s), Ok(5_452_597));
    // The tree itself is only read.
    assert!(!read(&dir.join("industry.toml")).contains("app_id"));
    assert!(rewrite.copy_to(&dir, &dir.join("inside")).is_err());
}

/// What a 1.0.x program's upgrade gets from 2.0's settings check: it runs
/// no rewrite, so a shared layer whose app ID would still move, or cannot
/// move, is refused, and settings with `[github] app_id` pass. Only the
/// shared layer is read, as the check reads it.
#[test]
fn an_app_id_that_would_still_move_is_refused_to_a_release_that_runs_no_rewrite() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app-id");
    let first = "make it in a pull request on the settings repository first";
    for (name, refused) in [
        ("only-secret", true),
        ("only-secret-not-an-id", true),
        ("only-setting", false),
        ("both-equal", false),
        ("both-different", false),
    ] {
        let case = root.join(name);
        let dir = tree_with(&read(&case.join("industry.toml")));
        let shared = read(&case.join("industry.env"));
        let rewrite = settings::rewrite(&dir).unwrap();
        let said = rewrite.unmoved_app_id(&shared);
        assert!(rewrite.files().is_empty(), "{name}: nothing changes");
        match (refused, said) {
            (false, None) => {}
            (true, Some(e)) if case.join("refused.txt").is_file() => {
                assert_eq!(e, read(&case.join("refused.txt")).trim_end(), "{name}");
            }
            (true, Some(e)) => {
                let change = read(&case.join("said.txt"))
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned();
                assert_eq!(
                    e,
                    format!(
                        "{change}; industry upgrade makes this change only from 2.0 on: {first}"
                    ),
                    "{name}"
                );
            }
            (_, said) => panic!("{name}: {said:?}"),
        }
    }
    // 2.0's own upgrade gives the check its copy with the ID moved: it passes.
    let case = root.join("only-secret");
    let dir = tree_with(&read(&case.join("industry.toml")));
    let shared = read(&case.join("industry.env"));
    let mut rewrite = settings::rewrite(&dir).unwrap();
    rewrite
        .move_app_id(&[("industry.env".to_owned(), shared.clone())])
        .unwrap();
    let copy = testing::TestDir::new("settings-app-id-moved");
    let at = copy.join("tree");
    rewrite.copy_to(&dir, &at).unwrap();
    assert_eq!(
        settings::rewrite(&at).unwrap().unmoved_app_id(&shared),
        None
    );
    // With a change in a later file, the move's own line is still the one said.
    let factory = dir.join("factories/acme-web/instance.env");
    let env = read(&factory);
    std::fs::write(&factory, format!("{env}TEHAS_ENERGY=on\n")).unwrap();
    let later = settings::rewrite(&dir).unwrap();
    assert!(
        later.changes.iter().any(|c| c.file != "industry.toml"),
        "{:?}",
        later.changes
    );
    let e = later.unmoved_app_id(&shared).unwrap();
    assert!(
        e.starts_with("industry.toml: [github] app_id = 5452597 added"),
        "{e}"
    );
}
