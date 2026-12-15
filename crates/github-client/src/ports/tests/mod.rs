//! The adapter's tests. The ports tree is private, so they live beside it
//! as modules of the crate's own tests rather than of `tests/it`, which
//! reaches only public items. No test calls GitHub: a live site here talks
//! to the shared fake, and a played one to its recording.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::fake;
use tehas_ports::{Caller, PersonKey, ProjectName};

use super::callers;
use super::keyring::Keyring;
use super::site::{GitHub, Options};
use super::tokens::Tokens;
use crate::App;

mod activity;
mod blueprints;
mod board;
mod board_cache;
mod board_changes;
mod bridge;
mod change_reads;
mod checks_fold;
mod code_host_reads;
mod deltas;
mod download_limit;
mod filed_by;
mod find_marked;
mod first_read;
mod host_writes;
mod identity_reads;
mod issues;
mod keyring;
mod laws_code_host;
mod laws_host_writes;
mod laws_identity;
mod laws_items;
mod laws_releases;
mod laws_writes;
mod ledger_holds;
mod marker_text;
mod marker_write;
mod markers_oracle;
mod mint;
mod operator_writes;
mod ours;
mod outcome;
mod p3;
mod p3_reads;
mod person_tokens;
mod prepare_one;
mod project_markers;
pub(super) mod questions;
mod reached;
mod reads;
mod recorded;
mod release_reads;
mod replay;
mod samples;
mod search;
mod set_target;
mod sign_in;
mod site;
mod tickets;
mod until;
mod writes;
mod writes_cache;
mod writes_more;

/// github-client's own test key, not a copy of anything of tehas's.
const PEM: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/test-app-key.pem"
));

/// The caller the tests count under.
const C: Caller = callers::WORKSHOP_SYNC;

/// The fixture project on the fake.
const REPO: &str = "acme/web";

/// The fixture project's REST root, which the adapter's tests build each
/// of its paths on: GitHub's path shape is named once here.
const REPO_PATH: &str = "/repos/acme/web";

fn app() -> App {
    App {
        id: 12345,
        pem: PEM.to_owned(),
    }
}

fn project(name: &str) -> ProjectName {
    ProjectName::new(name)
}

/// A site of `REPO` on a fake GitHub, with its store and keyring, and how
/// often the keyring told its caller of a sign-out.
struct Rig {
    fake: Arc<fake::Fake>,
    site: Arc<GitHub>,
    tokens: Arc<Tokens>,
    keyring: Arc<Keyring>,
    told: Arc<AtomicUsize>,
}

impl Rig {
    /// How many requests the fake was sent.
    fn requests(&self) -> u32 {
        sent(&self.fake)
    }

    fn told(&self) -> usize {
        self.told.load(Ordering::SeqCst)
    }
}

fn sent(fake: &fake::Fake) -> u32 {
    u32::try_from(fake.requests().len()).unwrap_or(u32::MAX)
}

fn keyring() -> (Arc<Keyring>, Arc<AtomicUsize>) {
    let told = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&told);
    let keyring = Arc::new(Keyring::new(move |_: &PersonKey, _: Option<&str>| {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    (keyring, told)
}

/// A live site on a fake GitHub, built on the test's runtime, with the
/// App's key; `change` sets anything else.
fn rig(change: impl FnOnce(&mut Options)) -> Rig {
    rig_on(fake::Script::default(), change)
}

/// `rig`, on a fake that answers by `script`.
fn rig_on(script: fake::Script, change: impl FnOnce(&mut Options)) -> Rig {
    let fake = Arc::new(fake::start(script));
    let (keyring, told) = keyring();
    let tokens = Arc::new(Tokens::new());
    let mut options = Options::new("industry-test", REPO, Arc::clone(&keyring));
    options.api = fake.url.clone();
    options.app = Some(app());
    options.tokens = Arc::clone(&tokens) as _;
    change(&mut options);
    let site = GitHub::new(options).expect("a site of the fake");
    Rig {
        fake,
        site,
        tokens,
        keyring,
        told,
    }
}
