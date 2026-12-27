//! The example's settings with an annex, for the unit tests of the library and
//! of the program.

use std::path::{Path, PathBuf};

/// The example settings copied into `repo`, Obeya registered on acme-web with
/// its release pinned to `v1.1.0`, and one `[[plugin]]` entry per name of
/// `plugins` (#2527 A3). Gives `repo`.
pub(crate) fn annex_settings(repo: impl Into<PathBuf>, plugins: &[&str]) -> PathBuf {
    let repo = repo.into();
    testing::copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    let toml = repo.join(Path::new("industry").with_extension("toml"));
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    let mut text = format!(
        "{text}\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
         annexes = [\"obeya\"]\n\
         \n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n\
         \n[annex.obeya.release]\ntag = \"v1.1.0\"\nkey = \"obeya-minisign.pub\"\n"
    );
    for (i, name) in plugins.iter().enumerate() {
        text.push_str(&format!(
            "\n[[plugin]]\nname = \"{name}\"\nrepo = \"https://plugins.example.org/example-org/tehas-plugin-{name}\"\ncommit = \"{commit}\"\nceiling = \"view\"\n",
            commit = format!("{:02x}", i).repeat(20),
        ));
    }
    std::fs::write(&toml, text).unwrap();
    std::fs::write(repo.join("obeya-minisign.pub"), "a key\n").unwrap();
    std::fs::write(
        repo.join("factories/acme-web/millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
    repo
}
