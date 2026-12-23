//! The door of an annex the settings register (#3225): the four routes
//! every annex has under `/annex/<name>/`, which are `take`, `serves`, `who`
//! and `signout`. Obeya's are the same routes with its own words
//! ([`workshop_sync::obeya`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use redact::Secret;
use settings::secrets::{same, secret};
use settings::view::annex;
use workshop_auth::Served;
use workshop_sync::obeya::{AnnexKeys, Grants};

/// 401 at the door of any name but Obeya's: no such annex, no key, another
/// annex's or a wrong one, all alike.
pub(crate) const KEY_REFUSED: &str = "The annex's key is missing or wrong.";
/// 404 of `who?factory=<f>` for a factory the annex is not on for.
pub(crate) const NOT_ON: &str = "The annex is not on for that factory.";

/// The kind a refusal that says one of these sentences is named by.
pub(crate) fn refusal_kind(sentence: &str) -> Option<&'static str> {
    match sentence {
        KEY_REFUSED => Some("key-refused"),
        NOT_ON => Some("not-on"),
        _ => None,
    }
}

/// What the door knows of one annex beside its key and its grants, which
/// are in the one [`AnnexKeys`].
#[derive(Debug)]
pub struct AnnexAccess {
    /// `[annex.<name>] url`: the one origin its sign-in's code goes to.
    pub(crate) origin: String,
    on: BTreeSet<String>,
}

impl AnnexAccess {
    /// The access of the annex at `origin`, on for the factories `on`.
    pub fn new(origin: String, on: impl IntoIterator<Item = String>) -> AnnexAccess {
        AnnexAccess {
            origin,
            on: on.into_iter().collect(),
        }
    }

    /// The factories it is on for.
    pub(crate) fn served(&self) -> Vec<&str> {
        self.on.iter().map(String::as_str).collect()
    }
}

impl Served for AnnexAccess {
    fn serves(&self, factory: &str) -> bool {
        self.on.contains(factory)
    }
    fn not_on(&self) -> &'static str {
        NOT_ON
    }
}

/// The doors the boot opens beside Obeya's.
#[derive(Debug, Default)]
pub struct AnnexDoors {
    /// Each annex whose door is open, by name.
    pub access: BTreeMap<String, AnnexAccess>,
    /// The keys read, of the shut doors too, for the known-values guard.
    pub read: Vec<Secret>,
    /// Why each other registered annex's door is shut, for the log and
    /// `industry status`. It names a file and never what is in it.
    pub shut: wire::ShutDoors,
}

/// The doors of the annexes `s` registers beside Obeya, with their keys in
/// `secrets`, and `keys` with theirs added. One annex's key that is missing,
/// empty or open to others shuts that annex's door and no other: the
/// workshop starts all the same. A key two annexes share tells neither from
/// the other, so both doors stay shut; Obeya, whose key is `obeya`, keeps
/// its own.
pub fn annex_doors(
    s: &settings::Settings,
    secrets: &Path,
    obeya: Option<&str>,
    mut keys: AnnexKeys,
) -> (AnnexDoors, AnnexKeys) {
    let mut doors = AnnexDoors::default();
    let mut read = Vec::new();
    let others = s.registry.iter().filter(|a| a.name != annex::NAME);
    for (spec, entry) in others.filter_map(|a| Some((a, annex::registered(s, a.name)?))) {
        match secret(&secrets.join(spec.key_env)) {
            Ok(key) => read.push((spec, entry, key)),
            Err(why) => {
                doors.shut.insert(spec.name.to_owned(), why);
            }
        }
    }
    for (spec, entry, key) in &read {
        let shares = |other: &str| same(other.as_bytes(), key.as_bytes());
        let twin = obeya
            .filter(|k| shares(k))
            .map(|_| annex::NAME)
            .or_else(|| {
                read.iter()
                    .find(|(b, _, k)| b.name != spec.name && shares(k))
                    .map(|(b, _, _)| b.name)
            });
        if let Some(twin) = twin {
            let why = format!("{} holds the same key as annex {twin}'s", spec.key_env);
            doors.shut.insert(spec.name.to_owned(), why);
            continue;
        }
        let on = s
            .factories
            .keys()
            .filter(|f| annex::listed(s, f).iter().any(|a| a == spec.name))
            .cloned();
        keys = keys
            .with_key(spec.name.to_owned(), key.clone())
            .with_grants(spec.name.to_owned(), Grants::of_words(&entry.grants));
        doors.access.insert(
            spec.name.to_owned(),
            AnnexAccess::new(entry.url.clone(), on),
        );
    }
    doors.read = read
        .into_iter()
        .map(|(_, _, key)| Secret::new(key))
        .collect();
    (doors, keys)
}
