//! The holder that signs: industry's App and the App's sign-in client,
//! held by the adapter listener so that the tokens the listener needs are
//! made in this one place and nowhere else.
//!
//! The App's JSON web token is signed for one call and used for that call
//! alone: never kept, never reused, never signed twice for one request.
//! It says who the caller is and nothing else: the header
//! `{"alg":"RS256","typ":"JWT"}`, a payload of `iat` one minute in the
//! past and `exp` nine minutes ahead (under GitHub's limit of ten), and
//! the App's id as `iss`, signed RS256 over the two base64url parts with
//! the App's RSA key. The listener signs it at most once per call, for the
//! App's requests of that call, and once for the client's of it.
//!
//! Nothing here prints a secret: no key, no token and no client secret
//! reaches a `Debug`, a record or a log line.

use super::app::App;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};

use super::signin::Client;

/// The App's key and the sign-in client's secret, the two secrets the
/// listener reads and the only place it reads them. A `Debug` of a holder
/// names its App's id and its client's id and no secret.
pub(crate) struct Holder {
    app: Option<App>,
    client: Option<Client>,
}

impl std::fmt::Debug for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Holder")
            .field("app", &self.app.as_ref().map(|a| a.id))
            .field("client", &self.client.as_ref().map(|c| c.id()))
            .finish_non_exhaustive()
    }
}

impl Holder {
    /// The holder of `app` and `client`, as the settings give them. With
    /// no app the listener mints nothing; with no client it makes no
    /// sign-in exchange.
    pub(crate) fn new(app: Option<App>, client: Option<Client>) -> Holder {
        Holder { app, client }
    }

    pub(crate) fn app(&self) -> Option<&App> {
        self.app.as_ref()
    }

    pub(crate) fn client(&self) -> Option<&Client> {
        self.client.as_ref()
    }

    /// Whether the holder holds an App to mint as.
    pub(crate) fn mints(&self) -> bool {
        self.app.is_some()
    }

    /// The App's JSON web token for one call, at `now` seconds since the
    /// epoch: signed now, for that call's requests alone, and forgotten
    /// with it. An error says the key could not sign, and never shows a
    /// byte of it.
    pub(crate) fn app_jwt(&self, now: u64) -> Result<String, String> {
        let app = self
            .app
            .as_ref()
            .ok_or("the gateway holds no key of the adapter's app")?;
        let key = key_pair(&app.pem)?;
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(format!(
            r#"{{"iat":{},"exp":{},"iss":"{}"}}"#,
            now.saturating_sub(60),
            now + 540,
            app.id
        ));
        let signed = format!("{header}.{payload}");
        let mut signature = vec![0; key.public().modulus_len()];
        key.sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            signed.as_bytes(),
            &mut signature,
        )
        .map_err(|_| "the key of the adapter's app could not sign".to_owned())?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

/// The RSA key of a PEM file, as GitHub hands it out (`BEGIN RSA PRIVATE
/// KEY`, PKCS#1) or converted to PKCS#8 (`BEGIN PRIVATE KEY`). The holder
/// reads its key the same way the App's own client does, and no further.
pub(crate) fn key_pair(pem: &str) -> Result<RsaKeyPair, String> {
    let block = |label: &str| {
        let begin = format!("-----BEGIN {label}-----");
        let end = format!("-----END {label}-----");
        let start = pem.find(&begin)? + begin.len();
        let len = pem[start..].find(&end)?;
        Some(
            pem[start..start + len]
                .split_whitespace()
                .collect::<String>(),
        )
    };
    let bad = || "the key of the adapter's app is not an RSA private key in PEM".to_owned();
    if let Some(b64) = block("RSA PRIVATE KEY") {
        let der = STANDARD.decode(b64).map_err(|_| bad())?;
        RsaKeyPair::from_der(&der).map_err(|_| bad())
    } else if let Some(b64) = block("PRIVATE KEY") {
        let der = STANDARD.decode(b64).map_err(|_| bad())?;
        RsaKeyPair::from_pkcs8(&der).map_err(|_| bad())
    } else {
        Err(bad())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test App key, the one testing keeps for the whole tree.
    fn key() -> App {
        let pem = include_str!("../../../testing/fixtures/test-app-key.pem");
        App {
            id: 77,
            pem: pem.to_owned(),
        }
    }

    fn b64url(part: &str) -> String {
        URL_SAFE_NO_PAD
            .decode(part)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default()
    }

    #[test]
    fn a_token_is_the_three_parts_it_is() {
        let holder = Holder::new(Some(key()), None);
        let jwt = holder.app_jwt(1_700_000_000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3, "header, payload, signature");
        assert_eq!(
            parts[0],
            URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#)
        );
        assert_eq!(
            b64url(parts[1]),
            r#"{"iat":1699999940,"exp":1700000540,"iss":"77"}"#,
            "a minute behind, nine ahead, the App's own id"
        );
        assert!(!parts[2].is_empty(), "signed");
    }

    #[test]
    fn a_token_is_signed_for_its_call_alone() {
        // The holder keeps nothing: two calls are two tokens, and nothing
        // of a token is held between them.
        let holder = Holder::new(Some(key()), None);
        let a = holder.app_jwt(1_700_000_000).unwrap();
        let b = holder.app_jwt(1_700_000_000).unwrap();
        assert_eq!(a, b, "the same minute signs the same bytes");
        assert_ne!(a, holder.app_jwt(1_700_000_001).unwrap());
    }

    #[test]
    fn a_holder_prints_no_secret() {
        let holder = Holder::new(
            Some(key()),
            Some(Client::new("Iv1.test".into(), "s3cret".into())),
        );
        let text = format!("{holder:?}");
        assert!(text.contains("77") && text.contains("Iv1.test"));
        let pem = include_str!("../../../testing/fixtures/test-app-key.pem");
        assert!(!text.contains(&pem[..40.min(pem.len())]));
        assert!(!text.contains("s3cret"));
    }

    #[test]
    fn without_an_app_nothing_is_signed() {
        let holder = Holder::new(None, None);
        assert!(!holder.mints());
        assert!(holder.app_jwt(0).is_err());
    }
}
