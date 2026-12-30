//! The switch of the read interface, which industry puts into the settings of a
//! factory that the workshop shows. A tehas that does not offer the interface yet
//! ends every command on it, `tehas update` too.

use super::keys::{secrets, shown};
use super::known::finished;
use super::ways::{Does, factory, merge, run};
use super::*;

const OFFERS: &str = "v2.4.0-alpha.5";
const ON: &str = "TEHAS_READ_SERVER=on";
const ENV: &str = "/home/tehas/.config/tehas/env";

/// A factory at `from` that the workshop shows, under an industry that carries [`OFFERS`].
fn shows(from: &str, to: &str) -> (Fake, Dirs, super::ways::State) {
    let (f, mut d, state) = factory(false, from, to, from);
    f.kit.set(OFFERS.to_owned()).unwrap();
    shown(&mut d);
    secrets(&d, &[("INDUSTRY_MCP_KEY_A", &"k".repeat(40))]);
    (f, d, state)
}

/// Whether each `~/.config/tehas/env` that was pushed has the switch, in order.
fn switched(f: &Fake) -> Vec<bool> {
    let bodies = f.port().bodies();
    let envs = bodies.iter().filter(|(_, path, _)| path.as_str() == ENV);
    envs.map(|(_, _, text)| String::from_utf8_lossy(text).lines().any(|l| l == ON))
        .collect()
}

/// The push before the update goes by the release that runs, and the one of the install
/// after it by the new one. The first alphas refuse the switch, and a 2.3 does not know it.
#[tokio::test(start_paused = true)]
async fn a_factory_gets_the_switch_once_its_tehas_takes_it() {
    for from in [
        "v2.3.4",
        "v2.4.0-alpha.1",
        "v2.4.0-alpha.2",
        "v2.4.0-alpha.3",
    ] {
        let (f, mut d, state) = shows(from, OFFERS);
        let (code, said) = run(&f, &mut d, &Does::Upgrade(OFFERS.to_owned())).await;
        assert_eq!(code, 0, "{from}: {said}");
        finished(&f, &state, OFFERS);
        assert_eq!(switched(&f), [false, true], "{from}");
        // One that was there already keeps it all the time.
        merge(&f, &d);
        let (code, said) = run(&f, &mut d, &Does::Drain).await;
        assert_eq!(code, 0, "{said}");
        let (code, said) = run(&f, &mut d, &Does::Create).await;
        assert_eq!(code, 0, "{said}");
        assert_eq!(switched(&f), [false, true, true], "{from}");
    }
}

/// A factory that goes back to a release that refuses the switch has none before that
/// release reads its settings.
#[tokio::test(start_paused = true)]
async fn a_factory_that_goes_back_loses_the_switch_first() {
    for to in ["v2.4.0-alpha.3", "v2.3.4"] {
        let (f, mut d, state) = shows(OFFERS, to);
        let (code, said) = run(&f, &mut d, &Does::Upgrade(to.to_owned())).await;
        assert_eq!(code, 0, "{to}: {said}");
        finished(&f, &state, to);
        assert_eq!(switched(&f), [false, false], "{to}");
    }
}

/// A create of a factory at such an alpha gives it none either.
#[tokio::test(start_paused = true)]
async fn a_create_at_an_alpha_that_refuses_the_switch_gives_none() {
    let at = "v2.4.0-alpha.3";
    let (f, mut d, state) = shows(at, at);
    for does in [Does::Drain, Does::Create, Does::Undrain] {
        let (code, said) = run(&f, &mut d, &does).await;
        assert_eq!(code, 0, "{does:?}: {said}");
    }
    finished(&f, &state, at);
    assert_eq!(switched(&f), [false]);
}
