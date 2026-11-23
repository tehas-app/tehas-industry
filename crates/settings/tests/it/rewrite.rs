//! `industry upgrade`'s rewrite of a 1.0.x tree to the 2.0 form, on the
//! cleaned fixtures in tests/fixtures/rewrite: each case is an industry.toml
//! (`before.toml`) or a factory's instance.env (`before.env`) before, the
//! file after and the changes said, one a line. tests/fixtures/unused-secrets
//! holds a layer of secrets and the names unset from it.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// A file's text in the 2.0 form and the changes said, or why it is refused.
type Rewritten = Result<(String, Vec<String>), String>;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rewrite")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn each_fixture_gives_its_2_0_text_and_its_changes() {
    let mut cases: Vec<_> = std::fs::read_dir(fixtures())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    cases.sort();
    assert!(cases.len() >= 8, "{cases:#?}");
    fn env(text: &str) -> Rewritten {
        Ok(settings::rewrite_instance_env(text))
    }
    for case in cases {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let (rewrite, ext): (fn(&str) -> Rewritten, _) = if case.join("before.env").is_file() {
            (env, "env")
        } else {
            (settings::rewrite_industry, "toml")
        };
        let before = read(&case.join(format!("before.{ext}")));
        let (text, changes) = rewrite(&before).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(text, read(&case.join(format!("after.{ext}"))), "{name}");
        let want: Vec<String> = read(&case.join("changes.txt"))
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(changes, want, "{name}");
        // The 2.0 form is a fixed point.
        let (again, more) = rewrite(&text).unwrap();
        assert_eq!((again.as_str(), more.len()), (text.as_str(), 0), "{name}");
    }
}

#[test]
fn a_file_that_is_not_toml_is_refused() {
    assert!(settings::rewrite_industry("[disk\npause_above = 1\n").is_err());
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

#[test]
fn a_rewritten_tree_loads_and_says_nothing_of_the_old_keys() {
    let dir = old_tree();
    let before = settings::load(&dir).unwrap();
    assert!(before.notes.iter().any(|n| n.contains("pause_above")));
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
/// for, so another factory's instance.env may hold one: the tree loads
/// before and after, and the rewrite takes it out with the file's mode kept.
#[test]
fn an_old_millwright_name_in_a_factory_is_dropped() {
    let dir = old_tree();
    let env = dir.join("factories/acme-web/instance.env");
    let text = format!("{}TEHAS_FIXER_LOGIN=acme-millwright\n", read(&env));
    std::fs::write(&env, &text).unwrap();
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(settings::load(&dir).is_ok());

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

/// A name `industry upgrade` unsets holds no live key: the upgrade would
/// delete it. The per-role apps' secrets, millwright's token, every secret
/// under the workshop's names before the renames and the MCP server's
/// caller key are each one.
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
        "GH_CYCLE_TOKEN",
    ] {
        assert!(settings::is_unused_secret(unset), "{unset}");
    }
    for kept in [
        "INDUSTRY_WORKSHOP_GATE_KEY",
        "INDUSTRY_CHAT",
        "INDUSTRY_MODEL_TOKEN_MAIN",
        "INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
    ] {
        assert!(!settings::is_unused_secret(kept), "{kept}");
    }
}
