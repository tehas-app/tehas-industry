use super::*;
use crate::plugin_at::tests::Repo;

const NEW: &[u8] = b"{\"at\": \"the tag\"}\n";

/// A clone with `v1.0.0` at the commit that is returned, and work after it.
fn clone(name: &str) -> (Repo, String) {
    let repo = Repo::new(name);
    repo.write(MANIFEST, NEW);
    let commit = repo.commit();
    repo.git(&["tag", "-a", "-m", "x", "v1.0.0"]);
    repo.write(MANIFEST, b"{\"at\": \"later\"}\n");
    repo.commit();
    (repo, commit)
}

fn read(dir: &Path, commit: &str) -> Result<Vec<u8>, String> {
    Clone::at(&crate::create::System, dir)?.manifest(commit)
}

fn tagged(dir: &Path, version: &str) -> Result<Option<String>, String> {
    Clone::at(&crate::create::System, dir)?.tagged(version)
}

/// Whatever the folder holds and its settings name, the commit's own manifest
/// is read, and no program of the clone's runs. Each setting is one that git
/// takes a program from.
#[test]
fn the_commit_is_read_and_nothing_of_the_clone_runs() {
    let (repo, commit) = clone("clone-hostile");
    let dir = repo.runner().to;
    let ran = dir.join("ran");
    let run = format!("touch {}", ran.display());
    let hook = dir.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\n{run}\n")).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    repo.write(".gitattributes", b"* filter=x diff=x\n");
    repo.write(MANIFEST, b"{\"at\": \"the folder\"}\n");
    for (key, value) in [
        ("core.fsmonitor", run.as_str()),
        ("core.pager", &run),
        ("core.sshCommand", &run),
        ("core.hooksPath", ".git/hooks"),
        ("core.alternateRefsCommand", &run),
        ("filter.x.smudge", &run),
        ("filter.x.clean", &run),
        ("diff.x.textconv", &run),
        ("diff.external", &run),
        ("gpg.program", &run),
        ("credential.helper", &format!("!{run}")),
        ("protocol.ext.allow", "always"),
        (
            "remote.origin.url",
            &format!("ext::sh -c {}", run.replace(' ', "% ")),
        ),
        ("remote.origin.promisor", "true"),
        ("extensions.partialClone", "origin"),
        ("core.repositoryFormatVersion", "1"),
    ] {
        repo.git(&["config", key, value]);
    }
    let _ = std::fs::remove_file(&ran);
    let c = Clone::at(&crate::create::System, &dir).unwrap();
    assert_eq!(c.tagged("1.0.0").unwrap(), Some(commit.clone()));
    assert_eq!(c.tagged("2.0.0").unwrap(), None);
    assert_eq!(c.manifest(&commit).unwrap(), NEW);
    assert!(c.origin().unwrap().starts_with("ext::"));
    // One the clone lacks is not fetched.
    let why = c.manifest(&"1".repeat(40)).unwrap_err();
    assert!(why.contains("can't read its commit 1111"), "{why}");
    let blob = repo.git(&["rev-parse", &format!("{commit}:{MANIFEST}")]);
    let at = dir.join(format!(".git/objects/{}/{}", &blob[..2], &blob[2..]));
    std::fs::remove_file(at).unwrap();
    let why = c.manifest(&commit).unwrap_err();
    assert!(why.contains("can't read its blob"), "{why}");
    assert!(!ran.exists(), "a program of the clone's ran");
}

/// A name in the clone is no proof of what stands under it: git reads an
/// object without a look at that.
#[test]
fn an_object_with_other_content_than_its_name_is_refused() {
    for kind in ["commit", "tree", "blob"] {
        let (repo, commit) = clone(&format!("clone-damaged-{kind}"));
        let dir = repo.runner().to;
        let id = |of: &str| match kind {
            "commit" => repo.git(&["rev-parse", of]),
            "tree" => repo.git(&["rev-parse", &format!("{of}^{{tree}}")]),
            _ => repo.git(&["rev-parse", &format!("{of}:{MANIFEST}")]),
        };
        let file = |id: &str| dir.join(format!(".git/objects/{}/{}", &id[..2], &id[2..]));
        let (at, other) = (id(&commit), id("HEAD"));
        std::fs::remove_file(file(&at)).unwrap();
        std::fs::copy(file(&other), file(&at)).unwrap();
        // git takes it as it is.
        repo.git(&["cat-file", "-e", &at]);
        let why = read(&dir, &commit).unwrap_err();
        assert!(
            why.contains(&format!("its {kind} {at} has other content")),
            "{why}"
        );
    }
}

/// A clone in each of the ways git keeps one: its objects in a pack, in
/// another clone's folder, a worktree's, one without files, and a folder
/// whose name git reads as a list or a quoted one.
#[test]
fn each_form_of_a_clone_is_read() {
    let (repo, commit) = clone("clone-forms");
    let dir = repo.runner().to;
    let odd = Repo::new("clone-forms-of");
    let of = odd.runner().to;
    let from = dir.to_str().unwrap();
    odd.git(&["clone", "--quiet", "--shared", from, "shared"]);
    odd.git(&["clone", "--quiet", "--bare", from, "bare"]);
    odd.git(&["clone", "--quiet", from, "a:b \"c\\d"]);
    let tree = of.join("tree");
    repo.git(&["worktree", "add", "--quiet", tree.to_str().unwrap()]);
    repo.git(&["gc", "--quiet"]);
    for at in [
        &dir,
        &of.join("shared"),
        &of.join("bare"),
        &of.join("a:b \"c\\d"),
        &tree,
    ] {
        assert_eq!(tagged(at, "1.0.0").unwrap(), Some(commit.clone()), "{at:?}");
        assert_eq!(read(at, &commit).unwrap(), NEW, "{at:?}");
    }
}

/// A folder that is no clone, one inside a clone of something else, and what
/// is no commit.
#[test]
fn what_is_no_clone_of_it_is_refused() {
    let (repo, commit) = clone("clone-none");
    let dir = repo.runner().to;
    std::fs::create_dir(dir.join("inside")).unwrap();
    // git splits its list of folders not to look above at each colon.
    let colon = dir.join("p:q");
    std::fs::create_dir_all(colon.join("outer/inside")).unwrap();
    repo.git(&["init", "--quiet", "p:q/outer"]);
    for at in [dir.join("inside"), colon.join("outer/inside")] {
        let why = read(&at, &commit).unwrap_err();
        assert!(why.contains("git reads no clone of yours there"), "{why}");
    }
    let why = read(&dir.join("gone\u{1b}[2J\n"), &commit).unwrap_err();
    assert!(!why.contains(char::is_control), "{why:?}");
    // A tag in a folder of the version's name is not the version's.
    repo.git(&["tag", "v3.0.0/x"]);
    assert_eq!(tagged(&dir, "3.0.0").unwrap(), None);
    for no_commit in ["HEAD", "--all", "v1.0.0"] {
        let why = read(&dir, no_commit).unwrap_err();
        assert!(why.contains("no full commit"), "{why}");
    }
    repo.git(&["tag", "v2.0.0", &format!("HEAD:{MANIFEST}")]);
    let why = tagged(&dir, "2.0.0").unwrap_err();
    assert!(why.contains("no commit that the clone has"), "{why}");
}

/// A clone of a part says what it lacks, and what to do.
#[test]
fn a_clone_of_a_part_says_what_it_lacks() {
    let (repo, commit) = clone("clone-part");
    repo.git(&["config", "uploadpack.allowFilter", "true"]);
    let from = format!("file://{}", repo.runner().to.display());
    let odd = Repo::new("clone-part-of");
    for (part, lacks) in [
        ("--depth=1", "commit"),
        ("--filter=tree:0", "tree"),
        ("--filter=blob:none", "blob"),
    ] {
        odd.git(&["clone", "--quiet", "--no-checkout", part, &from, lacks]);
        let why = read(&odd.runner().to.join(lacks), &commit).unwrap_err();
        assert!(why.contains(&format!("can't read its {lacks} ")), "{why}");
        assert!(why.contains("clone it again without them"), "{why}");
    }
}

/// An address that can hold a password is not shown, whatever its form.
#[test]
fn only_an_address_with_no_secret_is_shown() {
    for plain in [
        "git@example.org:acme/notes",
        "https://example.org/a",
        "../x",
    ] {
        assert_eq!(shown(plain), plain);
    }
    for secret in [
        "ssh://git@example.org/acme/notes",
        "https://me:hunter2@example.org/a",
        "me:hunter2@example.org/a",
        "https:/me:hunter2@example.org/a",
        "https://example.org/a?key=hunter2",
    ] {
        assert!(shown(secret).contains("which is not shown"), "{secret}");
    }
}

/// What the manifest at the root has to be is the same as over the network.
#[test]
fn a_manifest_of_another_form_is_refused() {
    let (repo, _) = clone("clone-manifest");
    let dir = repo.runner().to;
    let refused = |why: &str| {
        let commit = repo.commit();
        let got = read(&dir, &commit).unwrap_err();
        assert!(got.contains(why), "{got}");
    };
    repo.write(MANIFEST, &vec![b'x'; MANIFEST_MAX + 1]);
    refused("longer than the 65536 bytes");
    std::fs::remove_file(dir.join(MANIFEST)).unwrap();
    refused("there is no such file");
    std::os::unix::fs::symlink("other", dir.join(MANIFEST)).unwrap();
    refused("it is not a plain file");
}
