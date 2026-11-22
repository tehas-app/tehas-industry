//! The fake GitHub the host's commands meet, on the plain fake server: an
//! App's installation and its token, the App's login, a release's files and
//! a repository's tarball, each redirected to a storage of another origin as
//! GitHub's are. provision's tests and industry's ask it, so it is one fake
//! for both (it was industry's `tests/it/common` before I7 step 12). I4's
//! GitHub port and its fake take its place.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::fake_http;

/// The installation token [`GitHub`] mints.
pub const MINTED: &str = "ghs_minted_by_the_fake";

/// The installation of the app the fake GitHub gives on any owner but
/// `nobody`.
pub const INSTALLATION: u64 = 174742089;

/// A fake GitHub: it mints [`MINTED`] for any installation, gives the app's
/// installation [`INSTALLATION`] on any owner but `nobody` and its login
/// `acme-industry[bot]`, and answers `METHOD path` what a test sets; anything
/// else is 404.
#[derive(Clone)]
pub struct GitHub {
    fake: fake_http::Fake,
    /// The storage a release's file redirects to: another origin, as
    /// GitHub's is, so a test sees which requests carry a token.
    storage: fake_http::Fake,
    answers: Arc<Mutex<HashMap<String, fake_http::Answer>>>,
}

/// The ID and slug of a factory's own app on the fake GitHub.
pub const FACTORY_APP: (&str, &str) = ("77", "acme-web-app");

/// The `iss` of the JSON Web Token in a request's authorization header.
fn jwt_issuer(s: &fake_http::Seen) -> Option<String> {
    use base64::Engine;
    let auth = s.headers.get("authorization")?;
    let jwt = auth.strip_prefix("Bearer ")?;
    let payload = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    match &v["iss"] {
        serde_json::Value::String(t) => Some(t.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

impl Default for GitHub {
    fn default() -> GitHub {
        let answers: Arc<Mutex<HashMap<String, fake_http::Answer>>> = Arc::default();
        let table = answers.clone();
        let fake = fake_http::start_with(move |s| {
            let key = format!("{} {}", s.method, s.path);
            if let Some(a) = table.lock().unwrap().get(&key) {
                return a.clone();
            }
            if s.method == "POST" && s.path.ends_with("/access_tokens") {
                return fake_http::Answer::new(
                    201,
                    format!(r#"{{"token":"{MINTED}","expires_at":"2099-01-01T00:00:00Z"}}"#),
                );
            }
            if s.method == "GET"
                && s.path.starts_with("/repos/")
                && s.path.ends_with("/installation")
            {
                if s.path.starts_with("/repos/nobody/") {
                    return fake_http::Answer::new(404, r#"{"message":"Not Found"}"#);
                }
                return fake_http::Answer::new(200, format!(r#"{{"id":{INSTALLATION}}}"#));
            }
            if s.method == "GET" && s.path == "/app" {
                // The app is the one the JSON Web Token was signed as: a
                // factory's own app ([`FACTORY_APP`]) or industry's.
                if jwt_issuer(s).as_deref() == Some(FACTORY_APP.0) {
                    return fake_http::Answer::new(
                        200,
                        format!(r#"{{"slug":"{}","id":{}}}"#, FACTORY_APP.1, FACTORY_APP.0),
                    );
                }
                return fake_http::Answer::new(200, r#"{"slug":"acme-industry","id":5452597}"#);
            }
            fake_http::Answer::new(404, "")
        });
        let table = answers.clone();
        let storage = fake_http::start_with(move |s| {
            let key = format!("STORAGE {}", s.path);
            match table.lock().unwrap().get(&key) {
                Some(a) => a.clone(),
                None => fake_http::Answer::new(404, ""),
            }
        });
        GitHub {
            fake,
            storage,
            answers,
        }
    }
}

impl GitHub {
    /// `line` (`METHOD path`) answers `status` with `body`.
    pub fn set(&self, line: &str, status: u16, body: &str) {
        self.answers
            .lock()
            .unwrap()
            .insert(line.to_owned(), fake_http::Answer::new(status, body));
    }

    /// The release `tag` of `repo` carrying `files`, each a name and its
    /// body: GitHub's answer for the tag, and each file's download, which
    /// redirects to the fake storage as GitHub's does.
    pub fn release(&self, repo: &str, tag: &str, files: &[(&str, &str)]) {
        let mut answers = self.answers.lock().unwrap();
        let mut assets = Vec::new();
        for (name, body) in files {
            // Unique within this fake, as GitHub's asset ids are.
            let id = 1000 + answers.len();
            assets.push(format!(r#"{{"id":{id},"name":"{name}"}}"#));
            answers.insert(
                format!("GET /repos/{repo}/releases/assets/{id}"),
                fake_http::Answer::new(302, "")
                    .with_header("location", &format!("{}/{tag}/{name}", self.storage.url)),
            );
            answers.insert(
                format!("STORAGE /{tag}/{name}"),
                fake_http::Answer::new(200, *body),
            );
        }
        answers.insert(
            format!("GET /repos/{repo}/releases/tags/{tag}"),
            fake_http::Answer::new(
                200,
                format!(r#"{{"tag_name":"{tag}","assets":[{}]}}"#, assets.join(",")),
            ),
        );
    }

    /// `repo`'s tarball at `commit`, `body`, redirected to the fake storage
    /// as GitHub's is.
    pub fn tarball(&self, repo: &str, commit: &str, body: &str) {
        let mut answers = self.answers.lock().unwrap();
        answers.insert(
            format!("GET /repos/{repo}/tarball/{commit}"),
            fake_http::Answer::new(302, "").with_header(
                "location",
                &format!("{}/tarball/{repo}/{commit}", self.storage.url),
            ),
        );
        answers.insert(
            format!("STORAGE /tarball/{repo}/{commit}"),
            fake_http::Answer::new(200, body),
        );
    }

    pub fn url(&self) -> String {
        self.fake.url.clone()
    }

    /// Every request so far.
    pub fn seen(&self) -> Vec<fake_http::Seen> {
        self.fake.seen()
    }

    /// Every request to the storage so far.
    pub fn stored(&self) -> Vec<fake_http::Seen> {
        self.storage.seen()
    }

    /// `METHOD path` of every request so far.
    pub fn lines(&self) -> Vec<String> {
        self.seen().iter().map(fake_http::Seen::line).collect()
    }
}
