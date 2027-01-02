//! What deploy/README.md says to do for a key that changed while a factory's
//! create or upgrade ran, done as a person would do it: afterwards no file of the
//! machine has the old one.

use super::ways::{Does, factory, run};
use super::*;

const TAG: &str = "v2.3.0";
const OLD: &str = "old-0123456789-0123456789-0123456789";
const NEW: &str = "new-0123456789-0123456789-0123456789";
/// What puts the keys of now on a factory that runs.
const AGAIN: [Does; 3] = [Does::Drain, Does::Create, Does::Undrain];

/// The factory's secrets: the app's key, and `keys`.
pub(super) fn secrets(d: &Dirs, keys: &[(&str, &str)]) {
    let mut text = key_line();
    for (name, value) in keys {
        text.push_str(&format!("{name}={value}\n"));
    }
    std::fs::write(d.secrets.join("a.env"), text).unwrap();
}

/// The files of the machine with `text` in them.
fn holding(f: &Fake, text: &str) -> Vec<String> {
    let files = f.port().files(&a());
    let has = |b: &[u8]| String::from_utf8_lossy(b).contains(text);
    let with = files.iter().filter(|(_, b)| has(b));
    with.map(|(p, _)| p.as_str().to_owned()).collect()
}

/// `all`, one after the other, each to its end.
async fn done(f: &Fake, d: &mut Dirs, all: &[Does]) {
    for does in all {
        let (code, said) = run(f, d, does).await;
        assert_eq!(code, 0, "{does:?}: {said}");
    }
}

/// A factory that runs with `name` as [`OLD`] on its machine.
async fn running(name: &str, settings: impl Fn(&mut Dirs)) -> (Fake, Dirs) {
    let (f, mut d, _) = factory(false, TAG, TAG, TAG);
    settings(&mut d);
    secrets(&d, &[(name, OLD)]);
    done(&f, &mut d, &AGAIN).await;
    assert!(!holding(&f, OLD).is_empty(), "{name} is not on the machine");
    (f, d)
}

/// Through the gateway, which has a server for its pool.
fn through_the_gateway(d: &mut Dirs) {
    on_an_empty_pool(d);
    let gateway = d.settings.gateway.as_mut().unwrap();
    let server = settings::Server {
        models: Default::default(),
        url: "http://192.0.2.9/v1".to_owned(),
        token_env: None,
    };
    gateway.servers.insert("main".to_owned(), vec![server]);
}

/// A key that the factory can be without is taken away by the drain, the create
/// and the undrain, and a changed one is replaced.
#[tokio::test(start_paused = true)]
async fn a_create_takes_away_a_token_that_was_taken_out() {
    for keys in [&[][..], &[("GH_X", NEW)]] {
        let (f, mut d) = running("GH_X", |_| {}).await;
        secrets(&d, keys);
        done(&f, &mut d, &AGAIN).await;
        assert_eq!(holding(&f, OLD), Vec::<String>::new());
        assert_eq!(holding(&f, NEW).is_empty(), keys.is_empty());
    }
}

/// A key that the factory cannot be without: a create refuses to run while there
/// is none, with the machine as it was, and replaces it once there is one.
#[tokio::test(start_paused = true)]
async fn a_create_replaces_a_gateway_key_once_there_is_a_new_one() {
    const NAME: &str = "INDUSTRY_GATEWAY_KEY_A";
    let (f, mut d) = running(NAME, through_the_gateway).await;
    secrets(&d, &[]);
    let before = f.port().files(&a());
    done(&f, &mut d, &[Does::Drain]).await;
    let (code, said) = run(&f, &mut d, &Does::Create).await;
    assert!(code != 0 && said.contains(NAME), "{code}: {said}");
    assert!(f.port().files(&a()) == before, "the machine was touched");
    secrets(&d, &[(NAME, NEW)]);
    done(&f, &mut d, &AGAIN[1..]).await;
    assert_eq!(holding(&f, OLD), Vec::<String>::new());
    assert!(!holding(&f, NEW).is_empty());
}

/// The workshop shows factory `a`, by the settings on the disk too.
pub(super) fn shown(d: &mut Dirs) {
    with_workshop(d);
    // With `--tag` the settings are read again from the checkout.
    let toml = d.repo.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480\"\n\n\
             [[pool.main.servers]]\nurl = \"http://192.0.2.9/v1\"\n\n\
             [workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"a\"]\nmodel = \"m\"\n\
             pool = \"main\"\n",
    );
    let models = r#"{"providers":{"local":{"models":[{"id":"m","contextWindow":131072}]}}}"#;
    std::fs::write(d.repo.join("models.json"), models).unwrap();
    std::fs::write(&toml, text).unwrap();
    let env = "MW_MCP_URL=https://a.example.org/mcp\n";
    std::fs::write(d.repo.join("factories/a/millwright.env"), env).unwrap();
}

/// The chat's key, renewed: the install is marked as `secrets renew` marks it,
/// and the upgrade to the tag the factory runs replaces the key.
#[tokio::test(start_paused = true)]
async fn an_upgrade_replaces_an_mcp_key_that_was_renewed() {
    const NAME: &str = "INDUSTRY_MCP_KEY_A";
    let (f, mut d) = running(NAME, shown).await;
    let l = provision::layout::Layout::under(&d.root);
    let (lock, there) = provision::lifecycle::begin_again(&f, &l, "a", TAG).unwrap();
    assert!(there);
    drop(lock);
    secrets(&d, &[(NAME, NEW)]);
    done(&f, &mut d, &[Does::Upgrade(TAG.to_owned())]).await;
    assert_eq!(holding(&f, OLD), Vec::<String>::new());
    assert!(!holding(&f, NEW).is_empty());
}
