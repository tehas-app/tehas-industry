//! `industry upgrade`'s rewrite of a 1.0.x tree to the 2.0 form, through
//! `rewrite`, `copy`, `Rewrite::move_app_id` and `unused_secrets`.
//! tests/fixtures/unused-secrets holds a layer of secrets and the names unset
//! from it. tests/fixtures/app-id holds 1.0.x cases of the app's ID: an
//! industry.toml and the layers 1.0 read the ID from. The rewrite of a
//! factory's instance.env, on the fixtures in tests/fixtures/rewrite, is
//! tested in src/rewrite.rs.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The tree under `root` copied to `copy` and rewritten, as `industry
/// settings check` and the upgrade copy it.
fn rewritten(root: &Path, copy: &Path) -> Result<settings::Rewrite, String> {
    settings::copy(root, copy, true).map(|r| r.expect("the copy asked to be rewritten is"))
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A 1.0.x fixture read as the era it stands for: the rewrite under test is
/// history, its map-skipped strings name the release it migrates from, and
/// 1.0 wrote the old names. The fixtures hold the tree's present words, so
/// a case the frozen rewrite reads or answers is driven back through the
/// carry table: each carried new name becomes its old one.
fn as_1_x(text: &str) -> String {
    let mut out = text.to_owned();
    for (_, old, new) in settings::carry::CARRY {
        out = out.replace(new, old);
    }
    out
}

/// The ignored keys `old_tree`'s industry.toml holds, as their notes begin.
const OLD_KEYS: [&str; 4] = [
    "industry.toml: [mcp] is ignored, ",
    "industry.toml: [[app]] is ignored, ",
    "industry.toml: [disk] pause_above is ignored, ",
    "industry.toml: [disk] pause_undo is ignored, ",
];

/// A loadable 1.0.x tree holding keys 2.0 ignores, in industry.toml and in
/// the factory's instance.env, and none the rewrite changes.
fn old_tree() -> testing::TestDir {
    let dir = testing::TestDir::new("settings-rewrite");
    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "industry.toml",
        "[adapter]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n\n\
         [pool.main]\nceiling = 1\n\n[size.small]\ncpus = 2\nmemory_gib = 4\nconcurrency = 1\n\n\
         [disk]\npause_above = 92\npause_undo = 87\n\n\
         [mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\n\
         factories = [\"acme-web\"]\n\n\
         [[app]]\nname = \"billing\"\nrepo = \"acme/billing\"\nfactory = \"acme-web\"\nschema_floor = 3\n",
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

/// 2.0 ignores every key 1.0 accepted and 2.0 removes, so a 1.0.x tree
/// loads as it is, with a note for each, and the rewrite leaves it as it
/// is: a 1.0.x program's upgrade runs no rewrite, so a key the rewrite took
/// out would pass the check and be refused after the swap. A line of
/// instance.env that tehas 2.0 loads with a warning stays too.
#[test]
fn a_1_0_tree_loads_as_it_is_and_the_rewrite_leaves_it() {
    let dir = old_tree();
    let loaded = settings::load(&dir).unwrap();
    assert_eq!(loaded.notes.len(), OLD_KEYS.len(), "{:#?}", loaded.notes);
    for (note, key) in loaded.notes.iter().zip(OLD_KEYS) {
        assert!(note.starts_with(key), "{note}");
    }
    let industry = read(&dir.join("industry.toml"));
    let env = read(&dir.join("factories/acme-web/instance.env"));

    let rewrite = settings::rewrite(&dir).unwrap();
    assert_eq!(rewrite.factories(), ["acme-web".to_owned()]);
    assert!(rewrite.changes.is_empty(), "{:#?}", rewrite.changes);
    assert!(rewrite.files().is_empty());
    rewrite.write().unwrap();
    assert_eq!(read(&dir.join("industry.toml")), industry);
    assert_eq!(read(&dir.join("factories/acme-web/instance.env")), env);

    let scratch = testing::TestDir::new("settings-rewrite-copy");
    let copy = scratch.join("copy");
    assert!(rewritten(&dir, &copy).unwrap().changes.is_empty());
    assert_eq!(read(&copy.join("industry.toml")), industry);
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
    let env = "factories/acme-web/instance.env";
    let text = format!(
        "{}TEHAS_FIXER_LOGIN=acme-millwright\n",
        read(&dir.join(env))
    );
    std::fs::write(dir.join(env), &text).unwrap();
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let scratch = testing::TestDir::new("settings-rewrite-copy");
    let copy = scratch.join("copy");
    let changes = rewritten(&dir, &copy).unwrap().changes;
    assert_eq!(changes.len(), 1);
    assert_eq!(read(&dir.join(env)), text);
    assert!(!read(&copy.join(env)).contains("TEHAS_FIXER_LOGIN"));
    assert!(read(&copy.join(env)).contains("TEHAS_ENERGY=on"));
    assert!(!copy.join(".git").exists());
    assert!(settings::load(&copy).is_ok());
    assert!(settings::is_instance(&copy));
    assert!(!settings::is_instance(&copy.join("factories")));
    let e = rewritten(&dir, &dir.join("inside")).unwrap_err();
    assert!(e.contains("is inside the settings"), "{e}");
}

/// A file the copy must not read: one of root's alone on a host, outside
/// the tree, which a link in the tree points at.
const ROOTS_ONLY: &str = "a line only root may read\n";

/// The copy of `dir` refused, with its error, and nothing of [`ROOTS_ONLY`]
/// in what it left.
fn copy_refused(dir: &Path, name: &str) -> String {
    let scratch = testing::TestDir::new(name);
    let copy = scratch.join("copy");
    let e = rewritten(dir, &copy).unwrap_err();
    for e in walk(&scratch) {
        let bytes = std::fs::read(&e).unwrap_or_default();
        assert!(
            !String::from_utf8_lossy(&bytes).contains(ROOTS_ONLY.trim_end()),
            "{} holds the file the link points at",
            e.display()
        );
    }
    e
}

/// Every path under `dir`, links not followed.
fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let m = std::fs::symlink_metadata(&p).unwrap();
        if m.is_dir() {
            out.extend(walk(&p));
        }
        out.push(p);
    }
    out
}

/// A link in the settings to a file only root may read is not followed:
/// the copy stops with the link's path, and reads nothing through it.
/// Root copies the industry user's checkout, so the link is that user's.
#[test]
fn a_link_to_a_roots_only_file_is_not_followed() {
    let outside = testing::TestDir::new("settings-roots-file");
    let secret = outside.join("secret");
    std::fs::write(&secret, ROOTS_ONLY).unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
    for at in ["factories/acme-web/notes.md", "industry.toml"] {
        let dir = old_tree();
        let _ = std::fs::remove_file(dir.join(at));
        std::os::unix::fs::symlink(&secret, dir.join(at)).unwrap();
        let e = copy_refused(&dir, "settings-link-file");
        assert!(
            e.contains(&format!(
                "{at} is a symbolic link: the settings are copied without following one"
            )),
            "{at}: {e}"
        );
    }
}

/// A link in the settings to a folder is not followed or gone into: the
/// copy stops with the link's path, and nothing under the folder is read.
/// The tree given as a link is refused too.
#[test]
fn a_link_to_a_folder_is_not_followed() {
    let outside = testing::TestDir::new("settings-roots-folder");
    std::fs::write(outside.join("instance.env"), ROOTS_ONLY).unwrap();
    std::fs::write(outside.join("factory.toml"), ROOTS_ONLY).unwrap();
    let dir = old_tree();
    std::os::unix::fs::symlink(&*outside, dir.join("factories/acme-api")).unwrap();
    let e = copy_refused(&dir, "settings-link-folder");
    assert!(
        e.contains("factories/acme-api is a symbolic link: the settings are copied"),
        "{e}"
    );

    let dir = old_tree();
    let holder = testing::TestDir::new("settings-link-top");
    let top = holder.join("settings");
    std::os::unix::fs::symlink(&*dir, &top).unwrap();
    let e = copy_refused(&top, "settings-link-top-copy");
    assert!(
        e.contains(&format!("{} is a symbolic link", top.display())),
        "{e}"
    );
}

/// Anything in the settings that is neither a file nor a folder, here a
/// socket, is refused with its path, not opened.
#[test]
fn what_is_neither_a_file_nor_a_folder_is_refused() {
    let dir = old_tree();
    let _socket = std::os::unix::net::UnixListener::bind(dir.join("factories/acme-web/s")).unwrap();
    let scratch = testing::TestDir::new("settings-copy-socket");
    let e = rewritten(&dir, &scratch.join("copy")).unwrap_err();
    assert!(
        e.contains("factories/acme-web/s is neither a file nor a folder"),
        "{e}"
    );
}

/// A copied file keeps its read and run bits and its owner's write bit,
/// and no other: no one else may change the copy root loads, and no
/// set-user bit comes with it.
#[test]
fn a_copied_file_is_written_by_its_owner_alone() {
    let dir = old_tree();
    for (at, mode) in [
        ("industry.toml", 0o666),
        ("factories/acme-web/models.json", 0o4777),
    ] {
        std::fs::set_permissions(dir.join(at), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let scratch = testing::TestDir::new("settings-copy-mode");
    let copy = scratch.join("copy");
    rewritten(&dir, &copy).unwrap();
    for (at, mode) in [
        ("industry.toml", 0o644),
        ("factories/acme-web/models.json", 0o755),
    ] {
        let got = std::fs::metadata(copy.join(at))
            .unwrap()
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(got, mode, "{at}: {got:o}");
    }
}

/// A file with a second name, a hard link, is refused with its path: the
/// other name may be a file of another's, outside the tree.
#[test]
fn a_file_with_a_second_name_is_refused() {
    let dir = old_tree();
    let outside = testing::TestDir::new("settings-hard-link");
    std::fs::hard_link(
        dir.join("factories/acme-web/instance.env"),
        outside.join("other-name"),
    )
    .unwrap();
    let scratch = testing::TestDir::new("settings-copy-hard-link");
    let e = rewritten(&dir, &scratch.join("copy")).unwrap_err();
    assert!(
        e.contains("factories/acme-web/instance.env has more than one name (a hard link)"),
        "{e}"
    );
}

/// `old_tree` with a line the rewrite drops from the factory's
/// instance.env, copied and rewritten: the tree, the copy's folder, and
/// the rewrite, which writes that file back.
fn copied_with_a_change() -> (testing::TestDir, testing::TestDir, settings::Rewrite) {
    let dir = old_tree();
    let env = dir.join("factories/acme-web/instance.env");
    let text = format!("{}TEHAS_FIXER_LOGIN=acme-millwright\n", read(&env));
    std::fs::write(&env, text).unwrap();
    let scratch = testing::TestDir::new("settings-write-back");
    let rewrite = rewritten(&dir, &scratch.join("copy")).unwrap();
    assert_eq!(rewrite.files(), ["factories/acme-web/instance.env"]);
    (dir, scratch, rewrite)
}

/// What a folder outside the tree holds, by name and text.
fn held(dir: &Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(&p).unwrap_or_default(),
            )
        })
        .collect();
    out.sort();
    out
}

/// The rewrite written back into the tree goes through the folders the
/// copy opened: a factory's folder, or the tree itself, swapped for a link
/// after the copy is not written through, and nothing is written in the
/// folder the link points at. The checkout is the industry user's, and
/// root writes the rewrite back.
#[test]
fn a_folder_swapped_for_a_link_after_the_copy_is_not_written_through() {
    let outside = testing::TestDir::new("settings-write-back-outside");
    std::fs::write(outside.join("instance.env"), ROOTS_ONLY).unwrap();
    let before = held(&outside);

    let (dir, _scratch, rewrite) = copied_with_a_change();
    let factory = dir.join("factories/acme-web");
    std::fs::rename(&factory, dir.join("factories/moved")).unwrap();
    std::os::unix::fs::symlink(&*outside, &factory).unwrap();
    let e = rewrite.write_in(&dir).unwrap_err();
    assert!(
        e.contains("factories/acme-web is a symbolic link") && e.contains("no file was written"),
        "{e}"
    );
    assert_eq!(held(&outside), before);

    let holder = testing::TestDir::new("settings-write-back-top");
    let top = holder.join("settings");
    let env = top.join("factories/acme-web/instance.env");
    std::fs::create_dir_all(env.parent().unwrap()).unwrap();
    std::fs::write(&env, "TEHAS_FIXER_LOGIN=acme-millwright\n").unwrap();
    std::fs::write(top.join("industry.toml"), "").unwrap();
    let scratch = testing::TestDir::new("settings-write-back-top-copy");
    let rewrite = rewritten(&top, &scratch.join("copy")).unwrap();
    assert_eq!(rewrite.files(), ["factories/acme-web/instance.env"]);
    std::fs::rename(&top, holder.join("moved")).unwrap();
    std::fs::create_dir_all(outside.join("factories/acme-web")).unwrap();
    std::fs::write(outside.join("factories/acme-web/instance.env"), ROOTS_ONLY).unwrap();
    std::os::unix::fs::symlink(&*outside, &top).unwrap();
    let e = rewrite.write_in(&top).unwrap_err();
    assert!(
        e.contains(&format!("{} is a symbolic link", top.display())),
        "{e}"
    );
    assert_eq!(
        read(&outside.join("factories/acme-web/instance.env")),
        ROOTS_ONLY
    );
}

/// A factory's folder put in the place of the one the copy read, with the
/// very file the copy read moved into it, is not written in: the folder
/// is not the one copied.
#[test]
fn a_folder_replaced_after_the_copy_is_not_written_in() {
    let (dir, _scratch, rewrite) = copied_with_a_change();
    let factory = dir.join("factories/acme-web");
    let other = dir.join("factories/other");
    std::fs::create_dir(&other).unwrap();
    let text = read(&factory.join("instance.env"));
    std::fs::rename(factory.join("instance.env"), other.join("instance.env")).unwrap();
    std::fs::rename(&factory, dir.join("factories/moved")).unwrap();
    std::fs::rename(&other, &factory).unwrap();
    let e = rewrite.write_in(&dir).unwrap_err();
    assert_eq!(
        e,
        "factories/acme-web changed since it was copied; no file was written"
    );
    assert_eq!(read(&factory.join("instance.env")), text);

    // The tree itself put in another folder's place, with all it held
    // moved into that folder, is not written in either.
    let holder = testing::TestDir::new("settings-write-back-top-replaced");
    let top = holder.join("settings");
    let env = top.join("factories/acme-web/instance.env");
    std::fs::create_dir_all(env.parent().unwrap()).unwrap();
    std::fs::write(&env, "TEHAS_FIXER_LOGIN=acme-millwright\n").unwrap();
    std::fs::write(top.join("industry.toml"), "").unwrap();
    let scratch = testing::TestDir::new("settings-write-back-top-replaced-copy");
    let rewrite = rewritten(&top, &scratch.join("copy")).unwrap();
    let other = holder.join("other");
    std::fs::create_dir(&other).unwrap();
    for name in ["factories", "industry.toml"] {
        std::fs::rename(top.join(name), other.join(name)).unwrap();
    }
    std::fs::rename(&top, holder.join("moved")).unwrap();
    std::fs::rename(&other, &top).unwrap();
    let e = rewrite.write_in(&top).unwrap_err();
    assert_eq!(
        e,
        format!(
            "{} changed since it was copied; no file was written",
            top.display()
        )
    );
    assert_eq!(read(&env), "TEHAS_FIXER_LOGIN=acme-millwright\n");
}

/// A file put in the place of the one the copy read is not written over,
/// and the rewrite of the copy is written back when nothing was swapped.
#[test]
fn a_file_replaced_after_the_copy_is_not_written_over() {
    let (dir, _scratch, rewrite) = copied_with_a_change();
    let env = dir.join("factories/acme-web/instance.env");
    let text = read(&env);
    std::fs::rename(&env, dir.join("kept.env")).unwrap();
    std::fs::write(&env, &text).unwrap();
    let e = rewrite.write_in(&dir).unwrap_err();
    assert_eq!(
        e,
        "factories/acme-web/instance.env changed since it was copied; no file was written"
    );
    assert_eq!(read(&env), text);

    let (dir, scratch, rewrite) = copied_with_a_change();
    rewrite.write_in(&dir).unwrap();
    let env = "factories/acme-web/instance.env";
    assert_eq!(read(&dir.join(env)), read(&scratch.join("copy").join(env)));
    assert!(!read(&dir.join(env)).contains("TEHAS_FIXER_LOGIN"));
}

/// A home that holds a settings checkout with the tree two folders down,
/// as `settings_dir` places it (`<home>/settings/<team>/<tree>`), with a
/// line the rewrite drops from the factory's instance.env: the home, and
/// the tree's path through the checkout.
fn checkout_with_a_tree() -> (testing::TestDir, std::path::PathBuf) {
    let home = testing::TestDir::new("settings-checkout-home");
    let tree = home.join("settings/team/tree");
    let env = tree.join("factories/acme-web/instance.env");
    std::fs::create_dir_all(env.parent().unwrap()).unwrap();
    std::fs::write(&env, "TEHAS_FIXER_LOGIN=acme-millwright\n").unwrap();
    std::fs::write(tree.join("industry.toml"), "").unwrap();
    (home, tree)
}

/// `at`, a folder on the way to the tree, moved aside to `aside` and a
/// link to it put in its place.
fn swapped_for_a_link(at: &Path, aside: &Path) {
    std::fs::rename(at, aside).unwrap();
    std::os::unix::fs::symlink(aside, at).unwrap();
}

/// The settings checkout itself, above the tree `settings_dir` names, put
/// in the industry user's home as a link is not followed: the copy stops
/// with its path, and so does the write-back when the link is put there
/// after the copy, with nothing written in the folder it points at. Every
/// folder on the way from `/` is opened without following a link once a
/// folder above it is one another than root can change.
#[test]
fn a_link_at_the_checkout_is_not_followed() {
    let (home, tree) = checkout_with_a_tree();
    let checkout = home.join("settings");
    swapped_for_a_link(&checkout, &home.join("elsewhere"));
    let e = copy_refused(&tree, "settings-checkout-link-copy");
    assert!(
        e.contains(&format!("{} is a symbolic link", checkout.display())),
        "{e}"
    );

    let (home, tree) = checkout_with_a_tree();
    let checkout = home.join("settings");
    let scratch = testing::TestDir::new("settings-checkout-link-back");
    let rewrite = rewritten(&tree, &scratch.join("copy")).unwrap();
    assert_eq!(rewrite.files(), ["factories/acme-web/instance.env"]);
    swapped_for_a_link(&checkout, &home.join("elsewhere"));
    let e = rewrite.write_in(&tree).unwrap_err();
    assert!(
        e.contains(&format!("{} is a symbolic link", checkout.display()))
            && e.contains("no file was written"),
        "{e}"
    );
    let env = home.join("elsewhere/team/tree/factories/acme-web/instance.env");
    assert_eq!(read(&env), "TEHAS_FIXER_LOGIN=acme-millwright\n");
}

/// A link one folder above the tree, inside the checkout, is not followed
/// either, by the copy or by the write-back.
#[test]
fn a_link_one_folder_above_the_tree_is_not_followed() {
    let (home, tree) = checkout_with_a_tree();
    let team = home.join("settings/team");
    swapped_for_a_link(&team, &home.join("settings/other"));
    let e = copy_refused(&tree, "settings-team-link-copy");
    assert!(
        e.contains(&format!("{} is a symbolic link", team.display())),
        "{e}"
    );

    let (home, tree) = checkout_with_a_tree();
    let team = home.join("settings/team");
    let scratch = testing::TestDir::new("settings-team-link-back");
    let rewrite = rewritten(&tree, &scratch.join("copy")).unwrap();
    swapped_for_a_link(&team, &home.join("settings/other"));
    let e = rewrite.write_in(&tree).unwrap_err();
    assert!(
        e.contains(&format!("{} is a symbolic link", team.display()))
            && e.contains("no file was written"),
        "{e}"
    );
    let env = home.join("settings/other/tree/factories/acme-web/instance.env");
    assert_eq!(read(&env), "TEHAS_FIXER_LOGIN=acme-millwright\n");
}

/// The checkout put in another folder's place after the copy, with the
/// very tree the copy read moved into it, is not written in: the way to
/// the tree is not the one the copy walked.
#[test]
fn a_folder_above_the_tree_replaced_after_the_copy_is_not_written_in() {
    let (home, tree) = checkout_with_a_tree();
    let scratch = testing::TestDir::new("settings-checkout-replaced");
    let rewrite = rewritten(&tree, &scratch.join("copy")).unwrap();
    let checkout = home.join("settings");
    let other = home.join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::rename(checkout.join("team"), other.join("team")).unwrap();
    std::fs::rename(&checkout, home.join("moved")).unwrap();
    std::fs::rename(&other, &checkout).unwrap();
    let e = rewrite.write_in(&tree).unwrap_err();
    assert_eq!(
        e,
        format!(
            "a folder above {} changed since it was copied; no file was written",
            tree.display()
        )
    );
    let env = tree.join("factories/acme-web/instance.env");
    assert_eq!(read(&env), "TEHAS_FIXER_LOGIN=acme-millwright\n");
}

/// A group this process may give a file it owns, other than `not`: one of
/// its own other groups, or any group as root. None when it has no other.
fn another_group(not: u32) -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let field = |name: &str| -> Vec<u32> {
        status
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    if field("Uid:").get(1) == Some(&0) {
        return Some(if not == 1 { 2 } else { 1 });
    }
    field("Groups:").into_iter().find(|g| *g != not)
}

/// A file written back keeps the owner and the group of the file it
/// replaces: root writes the rewrite in the industry user's checkout, and
/// a file it left root's would be one that user can no longer read or
/// change. The group is given the file here as one of this process's own
/// other groups, so a write that made the file anew with the writer's
/// group would show; a test that is not root cannot give the file another
/// owner, and the owner rides the same call as the group. A user in no
/// second group cannot show this: the test then prints why and stops.
#[test]
fn a_written_back_file_keeps_its_owner_and_group() {
    use std::os::unix::fs::MetadataExt;
    let (dir, _scratch, rewrite) = copied_with_a_change();
    let env = dir.join("factories/acme-web/instance.env");
    let before = std::fs::metadata(&env).unwrap();
    // A process with no second group cannot show the group kept: the test
    // says so in one line and stops, rather than pass having shown nothing.
    let Some(group) = another_group(before.gid()) else {
        eprintln!(
            "skipped: the user running this test is in no second group, to give the file \
             a group a file made anew would not have"
        );
        return;
    };
    // The rewrite read the file's inode, so its group is changed in place.
    std::os::unix::fs::chown(&env, None, Some(group)).unwrap();
    rewrite.write_in(&dir).unwrap();
    let after = std::fs::metadata(&env).unwrap();
    assert_ne!(after.ino(), before.ino(), "the file was not replaced");
    assert_eq!((after.uid(), after.gid()), (before.uid(), group));
    assert!(!read(&env).contains("TEHAS_FIXER_LOGIN"));
    eprintln!("ran: the written back file kept its owner and group {group}");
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
/// for, so another factory's instance.env may hold one. tehas 2.0 refuses
/// it, so the rewrite takes it out with the file's mode kept, and leaves the
/// lines tehas 2.0 loads with a warning.
#[test]
fn an_old_millwright_name_in_a_factory_is_dropped() {
    let dir = old_tree();
    let env = dir.join("factories/acme-web/instance.env");
    let text = format!("{}TEHAS_FIXER_LOGIN=acme-millwright\n", read(&env));
    std::fs::write(&env, &text).unwrap();
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();

    let rewrite = settings::rewrite(&dir).unwrap();
    assert_eq!(rewrite.files(), ["factories/acme-web/instance.env"]);
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            "factories/acme-web/instance.env: TEHAS_FIXER_LOGIN dropped: millwright's name \
          before the rename, which nothing reads"
        ]
    );
    rewrite.write().unwrap();
    let after = read(&env);
    assert!(!after.contains("TEHAS_FIXER_LOGIN"), "{after}");
    assert!(after.contains("TEHAS_ENERGY=on\n"), "{after}");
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
            // The rewrite is history: its words, map-skipped, name the era
            // it migrates from; the old table's name is the carry table's
            // reverse map of the new one.
            &as_1_x(&format!(
                "{name} unset: industry acts as the one app in [adapter], and 2.0 does not read it"
            ))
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

/// The concierge's keys: its gateway key and its key to each factory's MCP
/// server, which 1.0's init made in the shared layer.
#[test]
fn the_concierges_keys_are_unset() {
    let case =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unused-secrets/concierge");
    let layer = read(&case.join("layer.env"));
    let unset = settings::unused_secrets(&layer);
    let names: Vec<&str> = unset.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        read(&case.join("unset.txt")).lines().collect::<Vec<_>>()
    );
    for (name, why) in &unset {
        assert_eq!(
            why,
            &format!("{name} unset: a key of the concierge, which 2.0 removes")
        );
    }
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
/// with a note; 2.0 ignores it, so the tree loads with one note however many
/// apps it holds, and the rewrite leaves it. Each app with a project name
/// that is no factory's is a layer the upgrade reads for its deploy token,
/// on every upgrade while `[[app]]` stays.
#[test]
fn a_tree_with_apps_loads_with_a_note_and_its_layers_are_read() {
    let dir = old_tree();
    let industry = dir.join("industry.toml");
    // billing and audit each name a layer 1.0 could read; acme-web is a
    // factory's name and industry one of industry's own, which 1.0 refused
    // as an app's, and the last has no name at all.
    let apps = [
        "name = \"audit\"\nrepo = \"acme/audit\"\nfactory = \"acme-web\"\n",
        "name = \"acme-web\"\n",
        "name = \"industry\"\n",
        "repo = \"acme/nameless\"\n",
    ];
    let mut text = read(&industry);
    for app in apps {
        text.push_str(&format!("\n[[app]]\n{app}"));
    }
    std::fs::write(&industry, &text).unwrap();
    let notes = settings::load(&dir).unwrap().notes;
    assert_eq!(
        notes.iter().filter(|n| n.contains("[[app]]")).count(),
        1,
        "{notes:#?}"
    );

    let rewrite = settings::rewrite(&dir).unwrap();
    assert_eq!(rewrite.app_layers(), ["billing", "audit"]);
    assert!(rewrite.changes.is_empty(), "{:#?}", rewrite.changes);
    rewrite.write().unwrap();
    assert_eq!(read(&industry), text);
    assert_eq!(
        settings::rewrite(&dir).unwrap().app_layers(),
        ["billing", "audit"]
    );
}

/// 1.0 loaded `app = []` as no apps; 2.0 ignores it with its note, and the
/// rewrite leaves it.
#[test]
fn an_empty_list_of_apps_loads_with_a_note() {
    let dir = old_tree();
    let industry = dir.join("industry.toml");
    let text = read(&industry);
    let at = text.find("\n[[app]]").unwrap();
    let text = format!("app = []\n\n{}", &text[..at]);
    std::fs::write(&industry, &text).unwrap();
    let notes = settings::load(&dir).unwrap().notes;
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("industry.toml: [[app]] is ignored, ")),
        "{notes:#?}"
    );
    let rewrite = settings::rewrite(&dir).unwrap();
    assert!(rewrite.app_layers().is_empty());
    assert!(rewrite.changes.is_empty(), "{:#?}", rewrite.changes);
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
        // The file holds the table when a header line names it under the
        // new name, words in a comment aside.
        let (_, new) = app_table();
        let holds_table = read(&case.join("industry.toml"))
            .lines()
            .any(|l| l.trim_start() == new);
        // A file that holds the table keeps its name, and the move speaks
        // it as the 1.x file wrote it: the expected words of that case are
        // driven back through the carry. A file with neither name gets the
        // table under the new name alone, and its expected words stand as
        // this release writes them.
        let era = |t: String| if holds_table { as_1_x(&t) } else { t };
        // A file with the table is read as the 1.x era wrote it; one with
        // neither name already stands there, its only carried word a
        // comment's.
        let before = if holds_table {
            as_1_x(&read(&case.join("industry.toml")))
        } else {
            read(&case.join("industry.toml"))
        };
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
                let text = as_1_x(&read(&case.join(&f)));
                (f, text)
            })
            .collect();
        let mut rewrite = settings::rewrite(&dir).unwrap();
        let moved = rewrite.move_app_id(&layers);
        if case.join("refused.txt").is_file() {
            let e = moved.expect_err(&name);
            assert_eq!(e, era(read(&case.join("refused.txt"))).trim_end(), "{name}");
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
        let want: Vec<String> = era(read(&case.join("said.txt")))
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(said, want, "{name}");
        rewrite.write().unwrap();
        let after = read(&dir.join("industry.toml"));
        let want = if case.join("after.toml").is_file() {
            era(read(&case.join("after.toml")))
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
    let dir = tree_with(&as_1_x(&read(&case.join("industry.toml"))));
    let copy = testing::TestDir::new("settings-app-id-copy");
    let at = copy.join("tree");
    let mut rewrite = rewritten(&dir, &at).unwrap();
    let layers = [(
        "industry.env".to_owned(),
        as_1_x(&read(&case.join("industry.env"))),
    )];
    let (written, _) = rewrite.move_app_id(&layers).unwrap();
    assert_eq!(written, Some(5_452_597));
    rewrite.write().unwrap();
    let s = settings::load(&at).unwrap();
    assert_eq!(settings::app_id(&s), Ok(5_452_597));
    // The tree itself is only read.
    assert!(!read(&dir.join("industry.toml")).contains("app_id"));
    assert!(rewritten(&dir, &dir.join("inside")).is_err());
    // Written in the tree, the same change lands there.
    rewrite.write_in(&dir).unwrap();
    assert_eq!(
        read(&dir.join("industry.toml")),
        read(&at.join("industry.toml"))
    );
}

/// What a 1.0.x program's upgrade gets from 2.0's settings check: it runs
/// no rewrite, so a shared layer whose app ID would still move, or cannot
/// move, is refused, and settings with `[adapter] app_id` pass. Only the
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
        let dir = tree_with(&as_1_x(&read(&case.join("industry.toml"))));
        let shared = as_1_x(&read(&case.join("industry.env")));
        let rewrite = settings::rewrite(&dir).unwrap();
        let said = rewrite.unmoved_app_id(&shared);
        assert!(rewrite.files().is_empty(), "{name}: nothing changes");
        match (refused, said) {
            (false, None) => {}
            // Neither name is in these files, so the refusal and the move
            // speak the new name as this release writes it.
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
    let dir = tree_with(&as_1_x(&read(&case.join("industry.toml"))));
    let shared = as_1_x(&read(&case.join("industry.env")));
    let copy = testing::TestDir::new("settings-app-id-moved");
    let at = copy.join("tree");
    let mut rewrite = rewritten(&dir, &at).unwrap();
    rewrite
        .move_app_id(&[("industry.env".to_owned(), shared.clone())])
        .unwrap();
    rewrite.write().unwrap();
    assert_eq!(
        settings::rewrite(&at).unwrap().unmoved_app_id(&shared),
        None
    );
    // With a change in a later file, the move's own line is still the one said.
    let factory = dir.join("factories/acme-web/instance.env");
    let env = read(&factory);
    std::fs::write(
        &factory,
        format!("{env}TEHAS_FIXER_LOGIN=acme-millwright\n"),
    )
    .unwrap();
    let later = settings::rewrite(&dir).unwrap();
    assert!(
        later.changes.iter().any(|c| c.file != "industry.toml"),
        "{:?}",
        later.changes
    );
    let e = later.unmoved_app_id(&shared).unwrap();
    assert!(
        // The file holds the table under neither name, so the move gives it
        // the new one and says that name as this release words it.
        e.starts_with("industry.toml: [adapter] app_id = 5452597 added"),
        "{e}"
    );
}

/// The App table's two names, the old one first, as the carry row keeps
/// the pair: the laws of the name a file has read it from the table they
/// prove, never from a copy of the words.
fn app_table() -> (&'static str, &'static str) {
    let (_, old, new) = *settings::carry::CARRY
        .iter()
        .find(|(kind, _, _)| *kind == "setting")
        .expect("the carry table carries the settings file's table row");
    (old, new)
}

/// An industry.toml holding the App table under one name, beside the
/// names every tree of these laws needs.
fn industry_with_table(table: &str) -> String {
    format!(
        "{table}\napp_id = 123456\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n\n\
         [pool.main]\nceiling = 1\n\n[size.small]\ncpus = 2\nmemory_gib = 4\nconcurrency = 1\n"
    )
}

/// A file that already holds the table under the old name keeps that name:
/// `industry upgrade`'s move of the app's ID edits that table alone, the
/// file stays byte-equal, no table under the other name appears, and what
/// the unsets say names the table the file holds, as the 1.x era wrote it.
#[test]
fn a_file_holding_the_old_table_keeps_it_and_never_gets_the_new_one() {
    let (old, new) = app_table();
    let dir = tree_with(&industry_with_table(old));
    let before = read(&dir.join("industry.toml"));
    let mut rewrite = settings::rewrite(&dir).unwrap();
    let layers = vec![
        (
            "industry.env".to_owned(),
            "INDUSTRY_GITHUB_APP_ID=123456\n".to_owned(),
        ),
        (
            "acme-web.env".to_owned(),
            "INDUSTRY_GITHUB_APP_ID=77\n".to_owned(),
        ),
    ];
    let (written, unset) = rewrite
        .move_app_id(&layers)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written, Some(123456), "the ID the file already holds");
    assert!(rewrite.files().is_empty(), "{:?}", rewrite.files());
    assert!(rewrite.changes.is_empty(), "{:?}", rewrite.changes);
    rewrite.write().unwrap();
    assert_eq!(read(&dir.join("industry.toml")), before);
    let text = read(&dir.join("industry.toml"));
    assert!(text.contains(old), "{text}");
    assert!(
        !text.contains(new),
        "the move never renames or adds a table: {text}"
    );
    let plain = &unset[0].as_ref().expect("the layer held the ID").1;
    assert_eq!(
        plain,
        &format!(
            "INDUSTRY_GITHUB_APP_ID unset: the app's ID is {old} app_id in industry.toml, \
             and 2.0 reads it only there"
        )
    );
    let differs = &unset[1].as_ref().expect("the layer held the ID").1;
    assert!(differs.contains("acme-web.env held 77"), "{differs}");
    assert!(
        differs.contains(&format!("1.0 acted as {old} app_id = 123456 instead")),
        "{differs}"
    );
    assert_eq!(settings::app_id(&settings::load(&dir).unwrap()), Ok(123456));
}

/// A file that already holds the table under the new name keeps it: the
/// move edits that table alone, no table under the old name appears, and
/// the unsets name the new one. 1.0 never read the new name, so what is
/// said of a layer whose secret differed names what 2.0 acts as, not what
/// 1.0 acted as.
#[test]
fn a_file_holding_the_new_table_keeps_it_and_never_gets_the_old_one() {
    let (old, new) = app_table();
    let dir = tree_with(&industry_with_table(new));
    let before = read(&dir.join("industry.toml"));
    let mut rewrite = settings::rewrite(&dir).unwrap();
    let layers = vec![
        (
            "industry.env".to_owned(),
            "INDUSTRY_GITHUB_APP_ID=123456\n".to_owned(),
        ),
        (
            "millwright.env".to_owned(),
            "INDUSTRY_GITHUB_APP_ID=77\n".to_owned(),
        ),
    ];
    let (written, unset) = rewrite
        .move_app_id(&layers)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written, Some(123456), "the ID the file already holds");
    assert!(rewrite.files().is_empty(), "{:?}", rewrite.files());
    assert!(rewrite.changes.is_empty(), "{:?}", rewrite.changes);
    rewrite.write().unwrap();
    assert_eq!(read(&dir.join("industry.toml")), before);
    let text = read(&dir.join("industry.toml"));
    assert!(text.contains(new), "{text}");
    assert!(
        !text.contains(old),
        "the move never renames or adds a table: {text}"
    );
    let plain = &unset[0].as_ref().expect("the layer held the ID").1;
    assert_eq!(
        plain,
        &format!(
            "INDUSTRY_GITHUB_APP_ID unset: the app's ID is {new} app_id in industry.toml, \
             and 2.0 reads it only there"
        )
    );
    let differs = &unset[1].as_ref().expect("the layer held the ID").1;
    assert!(differs.contains("millwright.env held 77"), "{differs}");
    assert!(
        differs.contains(&format!(
            "industry.toml holds {new} app_id = 123456, and 2.0 acts as it"
        )),
        "{differs}"
    );
    assert_eq!(settings::app_id(&settings::load(&dir).unwrap()), Ok(123456));
}

/// Only a file holding the table under neither name gets one, and it gets
/// the new name alone: the move writes the app's ID there, says it added
/// that name, and leaves the era's old name nowhere in the file or in what
/// it says. The ID then answers as the settings' own.
#[test]
fn a_file_holding_neither_name_gets_the_new_one() {
    let (old, new) = app_table();
    let dir =
        tree_with(&industry_with_table(new).replace(&format!("{new}\napp_id = 123456\n"), ""));
    let mut rewrite = settings::rewrite(&dir).unwrap();
    let layers = vec![(
        "industry.env".to_owned(),
        "INDUSTRY_GITHUB_APP_ID=123456\n".to_owned(),
    )];
    let (written, unset) = rewrite
        .move_app_id(&layers)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written, Some(123456));
    assert_eq!(rewrite.files(), ["industry.toml"]);
    rewrite.write().unwrap();
    let text = read(&dir.join("industry.toml"));
    assert!(text.contains(&format!("{new}\napp_id = 123456")), "{text}");
    assert!(!text.contains(old), "only the new name is written: {text}");
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].starts_with(&format!("industry.toml: {new} app_id = 123456 added")),
        "{said:#?}"
    );
    let plain = &unset[0].as_ref().expect("the layer held the ID").1;
    assert_eq!(
        plain,
        &format!(
            "INDUSTRY_GITHUB_APP_ID unset: the app's ID is {new} app_id in industry.toml, \
             and 2.0 reads it only there"
        )
    );
    assert_eq!(settings::app_id(&settings::load(&dir).unwrap()), Ok(123456));
}

/// The Obeya fixtures: `on-2.0` is a host that runs Obeya on 2.0, and
/// `out` the same tree after the guide's person has taken 2.0's names out,
/// the form both releases read.
fn obeya_fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/obeya-from-2.0")
        .join(name)
}

/// The carry of a 2.0 Obeya checkout (#2335): the copy the upgrade carries
/// is the `out` state of the fixtures, so 2.0 reads it before the swap and
/// 2.1 after, and the changes quote the lines the person writes back in
/// 2.1's names. The checkout itself keeps the old names and the load still
/// refuses them: the carry changes the copy alone, as every copy does,
/// until the upgrade writes it back.
#[test]
fn a_2_0_obeya_checkout_is_carried_to_what_both_releases_read() {
    let on_2_0 = obeya_fixture("on-2.0");
    let out = obeya_fixture("out");
    let before = read(&on_2_0.join("industry.toml"));
    let scratch = testing::TestDir::new("settings-obeya-carry");
    let copy = scratch.join("copy");
    let rewrite = settings::copy_carried(&on_2_0, &copy).unwrap();
    assert_eq!(
        rewrite.files(),
        ["industry.toml", "factories/acme-api/factory.toml"]
    );
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    assert!(
        said.iter()
            .any(|s| s.starts_with("industry.toml: [obeya] taken out")),
        "{said:#?}"
    );
    assert!(
        said.iter().any(|s| s.contains("[obeya.limits]")),
        "{said:#?}"
    );
    assert!(
        said.iter().any(|s| s.contains("annexes = [\"obeya\"]")),
        "{said:#?}"
    );
    assert!(
        said.iter().any(|s| {
            s.starts_with("factories/acme-api/factory.toml: [workshop] obeya = false")
                && s.contains("annexes = []")
        }),
        "{said:#?}"
    );

    // Parsed, the carried copy is the out fixture: what the guide leaves.
    let as_table = |p: &Path| read(p).parse::<toml::Table>().expect("TOML");
    assert_eq!(
        as_table(&copy.join("industry.toml")),
        as_table(&out.join("industry.toml"))
    );
    for f in [
        "factories/acme-api/factory.toml",
        "factories/acme-web/factory.toml",
    ] {
        assert_eq!(as_table(&copy.join(f)), as_table(&out.join(f)), "{f}");
    }
    let carried = settings::load(&copy).unwrap_or_else(|p| panic!("{p:?}"));
    assert!(!carried.obeya_on());

    // The checkout keeps the old names, and the load refuses them: the
    // refusal of the checkout itself stands while the copy is carried.
    let refused = settings::load(&on_2_0).expect_err("2.1 reads none of 2.0's names");
    let refused = format!("{refused:?}");
    assert!(
        refused.contains("[obeya] is not read since 2.1"),
        "{refused}"
    );
    assert!(
        refused.contains("[workshop] obeya is not read since 2.1"),
        "{refused}"
    );
    assert_eq!(
        read(&on_2_0.join("industry.toml")),
        before,
        "the fixture is only read"
    );

    // What the carry left is a fixed point: a carry of the copy changes
    // nothing.
    let again = scratch.join("again");
    assert!(
        settings::copy_carried(&copy, &again)
            .unwrap()
            .changes
            .is_empty()
    );
    assert!(settings::load(&again).is_ok());

    // Written back into the tree the copy was read from, the carried form
    // lands there: this is how the upgrade carries its own checkout.
    let tree = scratch.join("tree");
    settings::copy(&on_2_0, &tree, false).unwrap();
    let carried = settings::copy_carried(&tree, &scratch.join("carry")).unwrap();
    carried.write_in(&tree).unwrap();
    let loaded = settings::load(&tree).unwrap_or_else(|p| panic!("{p:?}"));
    assert!(!loaded.obeya_on());
    let industry = read(&tree.join("industry.toml"));
    assert!(!industry.contains("[obeya]"), "{industry}");
    assert!(!industry.contains("obeya.tehas"), "{industry}");
    assert!(
        industry.contains("[workshop]"),
        "the list's folder stays: {industry}"
    );
    assert!(!read(&tree.join("factories/acme-api/factory.toml")).contains("[workshop]"));
}
