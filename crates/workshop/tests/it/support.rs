//! The fixtures and stubs the workshop's test files share.

use queue::{Item, State};
use std::sync::Mutex;
use workshop_sessions::pacer::Input;
use workshop_sessions::session::Sink;

/// The factory most tests run.
pub const FACTORY: &str = "acme-web";
pub const REPO: &str = "acme/acme-web";
pub const LANDING: &str = "industry.example.org";
/// A factory the workshop knows, which Obeya is not on for and whose
/// dashboard does not show the wizard.
pub const OFF: &str = "acme-api";
pub const OBEYA: &str = "http://obeya.tehas";
pub const OBEYA_KEY: &str = "obeya-key-not-real";
pub const WIZARD: &str = "http://wizard.tehas";
pub const WIZARD_KEY: &str = "wizard-key-not-real";

/// Stands in for the session: keeps what it is handed.
#[derive(Default)]
pub struct Double(pub Mutex<Vec<Input>>);

impl Sink for Double {
    fn input(&self, i: Input) {
        self.0.lock().unwrap().push(i);
    }
}

impl Double {
    pub fn got(&self) -> Vec<Input> {
        self.0.lock().unwrap().clone()
    }
}

/// A sink that drops what it is handed.
#[derive(Default)]
pub struct Quiet;

impl Sink for Quiet {
    fn input(&self, _: Input) {}
}

/// The code in the frame page's script.
pub fn code_in(page: &str) -> String {
    let at = page.find("{code:\"").expect("a code in the page") + "{code:\"".len();
    page[at..at + 64].to_owned()
}

pub fn frame_path(origin: &str, challenge: &str) -> String {
    format!(
        "/auth/frame?origin={}&challenge={challenge}",
        workshop_auth::form(origin)
    )
}

pub fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("Issue {issue}"),
        state,
    }
}

pub fn seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
}

pub fn seconds_now() -> i64 {
    net::now()
}
