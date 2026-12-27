//! The keys that a create or an upgrade of a factory hands to its machine. The
//! run has the keys of its start: whoever waits for it looks at them before and
//! after, and a change of the secrets looks for such a run. The names are said
//! here, and deploy/README.md says what to do ([`GUIDE`]).

use provision::create::{Runner, takes_upstream};
use provision::layout::Layout;
use settings::view::{mcp_readers, models};
use settings::{AppSecret, FACTORY_APP_KEY, Factory, Settings, gateway_key_env, mcp_key_env};
use std::collections::BTreeMap;
use std::path::Path;

use crate::creds::{self, layer};

/// The part of deploy/README.md that has the ways, word for word its heading.
pub(crate) const GUIDE: &str = "A key that changed while a factory was created or upgraded";

/// The app's key is one key, whichever of its names it has.
const APP: &str = "the app's key";

/// What a person may be shown of each key, with its value.
type Keys = BTreeMap<String, String>;

/// The keys a run of `f` hands over as the secrets are now; `gateway` is whether
/// it goes through that one.
fn keys<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    f: &Factory,
    gateway: bool,
) -> Result<Keys, String> {
    let (shared, own) = (layer(None), layer(Some(&f.name)));
    let mut all = creds::shown_values(&creds::read(r, l, &shared)?, &shared);
    all.extend(creds::shown_values(&creds::read(r, l, &own)?, &own));
    // Asked of the settings alone, so no file of the client pair is opened.
    let pair = f.adapter_client_cert.is_some() || f.adapter_client_key.is_some();
    let app: &[&str] = if f.app.is_some() {
        &[FACTORY_APP_KEY]
    } else if pair && takes_upstream(&f.tag) {
        &[]
    } else {
        &AppSecret::Key.names()
    };
    let filled = |n: &&str| all.get(*n).filter(|v| !v.trim().is_empty()).cloned();
    let app = app.iter().find_map(filled);
    let chat = mcp_readers(s, &f.name);
    all.retain(|name, _| {
        if *name == gateway_key_env(&f.name) {
            gateway
        } else if *name == mcp_key_env(&f.name) {
            chat
        } else {
            // As `factory_tokens` leaves them out.
            !name.to_ascii_uppercase().contains("INDUSTRY_") && name != settings::CYCLE_TOKEN
        }
    });
    all.extend(app.map(|value| (APP.to_owned(), value)));
    Ok(all)
}

/// The keys of a run as they were before it began, in memory alone.
pub struct Before {
    s: Settings,
    factory: String,
    gateway: bool,
    keys: Result<Keys, String>,
}

impl Before {
    /// For the factory command `rest`, before its unit is started; None for one
    /// that hands over no key. Settings that do not load, the run says itself.
    pub fn of<R: Runner>(r: &R, l: &Layout, dir: &Path, rest: &[String]) -> Option<Before> {
        let ["create" | "upgrade", factory, ..] =
            rest.iter().map(String::as_str).collect::<Vec<_>>()[..]
        else {
            return None;
        };
        let loaded = provision::layout::load_settings(l, dir).ok()?;
        let s = &loaded.settings;
        let f = s.factories.get(factory)?;
        // This looks for a file of the settings, which are gone with `loaded`.
        let gateway = models(s, f).is_ok_and(|m| m.is_some());
        Some(Before {
            keys: keys(r, l, s, f, gateway),
            factory: factory.to_owned(),
            gateway,
            s: loaded.settings,
        })
    }

    /// Say which keys changed since, now that the run has ended, or `failed`.
    pub fn told<R: Runner>(self, r: &R, l: &Layout, failed: bool, say: &mut impl FnMut(&str)) {
        let f = &self.factory;
        let after = keys(r, l, &self.s, &self.s.factories[f], self.gateway);
        let (before, now) = match self.keys.and_then(|before| Ok((before, after?))) {
            Ok(both) => both,
            Err(e) => {
                return say(&format!(
                    "could not see whether a key changed while this ran: {e}; if one did, follow \
                     \"{GUIDE}\" in deploy/README.md"
                ));
            }
        };
        let changed = now.iter().filter(|(n, v)| before.get(*n) != Some(v));
        let changed: Vec<&str> = changed.map(|(n, _)| n.as_str()).collect();
        let gone = before.keys().filter(|n| !now.contains_key(*n));
        let gone: Vec<&str> = gone.map(String::as_str).collect();
        if changed.is_empty() && gone.is_empty() {
            return;
        }
        if failed {
            say("the run failed, and keys changed too: the guide below says which to mend first");
        }
        for (what, names) in [("changed", changed), ("taken out", gone)] {
            if !names.is_empty() {
                say(&format!("{what} while this ran: {}", names.join(", ")));
            }
        }
        say(&format!(
            "a new key is not at work in {f} yet, and an old one, or one taken out, may still open \
             what it opened: follow \"{GUIDE}\" in deploy/README.md from its top"
        ));
    }
}

/// Say, after a change of `layer`, which creates and upgrades are at work that
/// may hand out the keys of before it.
pub(crate) fn at_work<R: Runner>(r: &R, layer: &str, say: &mut impl FnMut(&str)) {
    let of = match layer.strip_suffix(".env") {
        _ if layer == self::layer(None) => "*",
        Some(own) if creds::OWN_LAYERS.contains(&own) => return,
        Some(f) => f,
        None => return,
    };
    // As `creds::factory_unit` names them, with the process at the end.
    let units =
        ["create", "upgrade"].map(|op| format!("industry-factory-{op}-{of}-[0-9]*.service"));
    let list = argv_owners::systemd_argv_units(
        "list-units",
        &["--plain", "--no-legend", "--full"],
        &[&units[0], &units[1]],
    );
    let args: Vec<String> = list[1..].iter().map(|a| (*a).to_owned()).collect();
    match r.ask(list[0], &args) {
        Ok(o) if o.ok() => {
            let text = String::from_utf8_lossy(&o.stdout);
            for unit in text.lines().filter_map(|l| l.split_whitespace().next()) {
                say(&format!(
                    "{unit} is at work and may hand out the keys as they were: the command that \
                     waits for it says at its end whether a key of that factory changed, and what \
                     to do. If nobody waits for it any more, \
                     look at \"{GUIDE}\" in deploy/README.md once it has ended"
                ));
            }
        }
        _ => say(&format!(
            "whether a create or an upgrade of a factory is at work is not known ({}): one that \
             is may hand out the keys as they were",
            list.join(" ")
        )),
    }
}
