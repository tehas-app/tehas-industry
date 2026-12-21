//! `industry_host::plugin_list_refused`, the trust guard of #2527 A3: a
//! `[[plugin]]` entry may not take the name of a plugin an annex that is
//! on embeds. It reads the kept vouched set of the release each on annex
//! pins, through the one function of the annex module, and says each
//! entry that names one of its plugins with the one sentence. Pure of
//! machine: the settings copy, the host's layout and the kept files are
//! made here.

use std::path::{Path, PathBuf};

use industry_host::plugin_list_refused;
use testing::TestDir;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

const PINNED: &str = "\n[annex.obeya.release]\ntag = \"v1.1.0\"\nkey = \"obeya-minisign.pub\"\n";

/// The example settings with Obeya registered and `release` as its pin's
/// table, and a `[[plugin]]` entry per name of `plugins`, each pinned to
/// a commit of its own.
fn settings(plugins: &[&str], release: &str) -> (TestDir, provision::layout::Layout, PathBuf) {
    let root = TestDir::new("industry-host-plugins");
    let repo = root.join("settings");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    let mut text = format!(
        "{text}\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
         annexes = [\"obeya\"]\n\
         \n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n{release}"
    );
    for (i, name) in plugins.iter().enumerate() {
        text.push_str(&format!(
            "\n[[plugin]]\nname = \"{name}\"\nrepo = \"https://github.com/example-org/tehas-plugin-{name}\"\ncommit = \"{commit}\"\nceiling = \"view\"\n",
            commit = format!("{:02x}", i).repeat(20),
        ));
    }
    std::fs::write(&toml, text).unwrap();
    std::fs::write(repo.join("obeya-minisign.pub"), "a key\n").unwrap();
    let web = repo.join("factories/acme-web");
    std::fs::write(
        web.join("millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
    settings::load(&repo).unwrap_or_else(|p| panic!("{:?}", p.0));
    let l = provision::layout::Layout::under(&root);
    (root, l, repo)
}

/// The kept set of tag `tag` for the registry's annex under `l`'s
/// releases folder, vouching for `plugins`, each with its own digest. A
/// set of `tag` other than the folder's, or of bytes that are not a set
/// at all, stands in for a tampered one.
fn keep(l: &provision::layout::Layout, folder_tag: &str, tag: &str, plugins: &[&str]) {
    let at = l
        .annex_releases(settings::view::annex::NAME)
        .join(folder_tag);
    std::fs::create_dir_all(&at).unwrap();
    let plugins: Vec<String> = plugins
        .iter()
        .enumerate()
        .map(|(i, n)| {
            format!(
                "{{\"name\":\"{n}\",\"repo_id\":\"r\",\"commit\":\"{}\",\"package_sha256\":\"{}\"}}",
                "0".repeat(40),
                format!("{:02x}", i + 1).repeat(32)
            )
        })
        .collect();
    std::fs::write(
        at.join("vouched.json"),
        format!(
            "{{\"annex\":\"{}\",\"tag\":\"{tag}\",\"annex_release\":\"1.1\",\"key_sha256\":\"{}\",\"plugins\":[{}]}}",
            settings::view::annex::NAME,
            "a".repeat(64),
            plugins.join(",")
        ),
    )
    .unwrap();
}

/// The refusal names the plugin and the annex of the registry, in the one
/// sentence, and is the settings refusal the command gives (78 is the
/// command's; here it is the line and its absence that are checked).
fn refusal(plugin: &str) -> String {
    format!(
        "{plugin} comes with annex {}; it has no entry of its own",
        settings::view::annex::NAME
    )
}

/// An entry whose name is one the pinned release embeds is refused with
/// exactly that sentence; entries that name nothing embedded pass.
#[test]
fn an_entry_naming_an_embedded_plugin_is_refused() {
    let (_root, l, repo) = settings(&["board", "room", "roomy", "roo"], PINNED);
    keep(&l, "v1.1.0", "v1.1.0", &["room", "board"]);
    let refused = plugin_list_refused(&l, &s(&repo), &repo);
    assert_eq!(refused, [refusal("board"), refusal("room")]);
}

/// The name is taken as it stands: a longer name, a shorter one and a
/// name of the set the entry does not carry each pass, and no entry means
/// nothing refused.
#[test]
fn only_the_exact_name_is_refused() {
    let (_root, l, repo) = settings(&["roomy", "roo", "boardx"], PINNED);
    keep(&l, "v1.1.0", "v1.1.0", &["room"]);
    assert!(plugin_list_refused(&l, &s(&repo), &repo).is_empty());
    let (_root, l, repo) = settings(&[], PINNED);
    keep(&l, "v1.1.0", "v1.1.0", &["room"]);
    assert!(plugin_list_refused(&l, &s(&repo), &repo).is_empty());
}

/// A name an annex adds later is refused the same way: the entry is not
/// looked at when the release is pinned, and not when it is applied, but
/// against what the kept set of the pinned release says today. A second
/// embedded name of the same set brings its own line.
#[test]
fn a_name_the_annex_adds_later_is_refused_too() {
    let (_root, l, repo) = settings(&["room", "board"], PINNED);
    keep(&l, "v1.1.0", "v1.1.0", &["room"]);
    let refused = plugin_list_refused(&l, &s(&repo), &repo);
    assert_eq!(refused, [refusal("room")]);
    // The next release of the same tag embeds one plugin more: the entry
    // naming it is refused once the kept set says it.
    let (_root, l, repo) = settings(&["room", "board"], PINNED);
    keep(&l, "v1.1.0", "v1.1.0", &["room", "board"]);
    let refused = plugin_list_refused(&l, &s(&repo), &repo);
    assert_eq!(refused, [refusal("room"), refusal("board")]);
}

/// An annex industry runs no release of is on nowhere: its kept set, if
/// one stood from an earlier pin, guards nothing. And no kept set of the
/// pinned tag names nothing: an entry passes, never a guess.
#[test]
fn an_annex_not_on_and_no_kept_set_refuse_nothing() {
    let (_root, l, repo) = settings(&["room"], "");
    keep(&l, "v1.1.0", "v1.1.0", &["room"]);
    assert!(plugin_list_refused(&l, &s(&repo), &repo).is_empty());
    let (_root, l, repo) = settings(&["room"], PINNED);
    assert!(plugin_list_refused(&l, &s(&repo), &repo).is_empty());
}

/// Only the pinned tag's own set speaks: a set kept under another tag is
/// nothing, even one whose own words name the pinned tag.
#[test]
fn a_set_of_another_tag_is_nothing() {
    let (_root, l, repo) = settings(&["room"], PINNED);
    keep(&l, "v9.9.9", "v1.1.0", &["room"]);
    assert!(plugin_list_refused(&l, &s(&repo), &repo).is_empty());
}

/// A set that is there and does not read names its fault and guards
/// nothing else: the guard cannot vouch for embedded names it cannot
/// read, and the run the check judges stops the way a malformed setting
/// does. No entry is refused on an unread set by name.
#[test]
fn a_set_that_does_not_read_is_said() {
    let (_root, l, repo) = settings(&["room"], PINNED);
    keep(&l, "v1.1.0", "v1.1.0", &["room"]);
    let at = l
        .annex_releases(settings::view::annex::NAME)
        .join("v1.1.0")
        .join("vouched.json");
    std::fs::write(&at, "{").unwrap();
    let refused = plugin_list_refused(&l, &s(&repo), &repo);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].contains(settings::view::annex::NAME),
        "{refused:?}"
    );
    assert!(refused[0].contains("does not read"), "{refused:?}");
    assert!(
        !refused.iter().any(|r| r.contains("comes with annex")),
        "an entry was refused on a set that does not read: {refused:?}"
    );
}

/// A set that does not read refuses nothing while the list is empty: no
/// entry is there for it to rule out, and the fault stays the status's
/// (`plugins_fault`), never the settings'.
#[test]
fn a_set_that_does_not_read_refuses_no_empty_list() {
    let (_root, l, repo) = settings(&[], PINNED);
    keep(&l, "v1.1.0", "v1.1.0", &["room"]);
    let at = l
        .annex_releases(settings::view::annex::NAME)
        .join("v1.1.0")
        .join("vouched.json");
    std::fs::write(&at, "{").unwrap();
    let refused = plugin_list_refused(&l, &s(&repo), &repo);
    assert!(refused.is_empty(), "{refused:?}");
}

/// The settings of a copy, loaded: the guard reads the same file it
/// judges, so it is taken with the tree.
fn s(repo: &Path) -> settings::Settings {
    settings::load(repo).unwrap_or_else(|p| panic!("{:?}", p.0))
}

/// An industry.toml whose plugin list does not parse is said with the
/// parser's error, which quotes the line: a token on it is hidden, plain,
/// behind a written line end or behind a colour code, and the line's
/// number is still said.
#[test]
fn a_broken_line_is_said_without_its_secret() {
    let sample = redact::secret_samples()
        .into_iter()
        .find(|s| s.shape == redact::Shape::GithubToken)
        .expect("the corpus has a host's token");
    let mut shown = Vec::new();
    for before in ["", r"x\n", "\u{1b}[31m"] {
        let dir = TestDir::new("industry-host-plugins-broken");
        let broken = format!(
            "[[plugin]]\nname = \"board\"\nnote = {before}{}\n",
            sample.value
        );
        std::fs::write(dir.join("industry.toml"), broken).unwrap();
        let e = industry_host::plugin_list(dir.path()).unwrap_err();
        assert!(e.contains("line 3"), "{before:?}: {e}");
        shown.extend(sample.shows_in(&e).then_some(e));
    }
    assert!(shown.is_empty(), "the token shows in {shown:#?}");
}
