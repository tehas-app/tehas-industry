//! The port of the server the agents' models answer from: which models an
//! endpoint offers, and whether one of them reads a picture.
//!
//! A plugin's `model.chat` call still asks the same server beside this
//! port, in the core's `plugin::modelcall`, with a body and limits of its
//! own. It is to follow, as a method here.

use std::fmt;

/// One address models answer at.
#[derive(Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ModelEndpoint {
    /// The base address, as the host's model list writes it.
    pub url: String,
    /// The key as the list writes it: a word, or the name of the variable
    /// that holds the token. The adapter reads the variable, so no token
    /// passes through the port.
    pub key: String,
    /// The token itself, for a caller that has no list yet.
    held: Option<String>,
}

impl ModelEndpoint {
    /// The endpoint at `url`, asked with `key`.
    pub fn new(url: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            key: key.into(),
            held: None,
        }
    }

    /// The endpoint at `url`, asked with the token the caller holds: one a
    /// person has just given, which no variable has yet.
    pub fn holding(url: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            held: Some(token.into()),
            ..Self::new(url, "")
        }
    }

    /// The token of [`holding`](Self::holding).
    pub fn held(&self) -> Option<&str> {
        self.held.as_deref()
    }
}

/// The address `url` as a person may be shown it: a name and a password
/// before the host are left out. Everything up to the last `@` goes, so that
/// a password with a slash in it goes too. An address with an `@` in its path
/// is then shown with the wrong host, on purpose: a password never shows.
pub fn shown_address(url: &str) -> String {
    let Some((before, host)) = url.rsplit_once('@') else {
        return url.to_string();
    };
    match before.split_once("://") {
        Some((scheme, _)) => format!("{scheme}://{host}"),
        None => host.to_string(),
    }
}

/// The address alone, with no password in it: a key is shown nowhere.
impl fmt::Debug for ModelEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelEndpoint")
            .field("url", &shown_address(&self.url))
            .finish_non_exhaustive()
    }
}

/// Why an endpoint gave no list of its models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoModels {
    /// The program that asks could not be started.
    NotAsked,
    /// The server refused the request, with the HTTP status where it is known.
    Refused(Option<u16>),
    /// The server refused the key, with this HTTP status.
    KeyRefused(u16),
    /// The server has nothing at the address, with this HTTP status.
    NotThere(u16),
    /// The address cannot be read as one.
    BadAddress,
    /// The host of the address is not known.
    NoHost,
    /// Nothing accepts a connection at the address.
    NoConnection,
    /// No answer in the time it was given.
    Late,
    /// No answer, for another reason.
    Silent,
    /// It answered, and offers no model.
    Empty,
    /// It answered with something that is no list of models.
    NoList,
}

/// The server the agents' models answer from.
pub trait ModelServer {
    /// The names of the models `at` offers. An entry with no name is left
    /// out, so the list may be empty.
    fn offered(&self, at: &ModelEndpoint) -> Result<Vec<String>, NoModels>;

    /// Whether `model` answers a request that holds a picture. False for
    /// every failure.
    fn reads_image(&self, at: &ModelEndpoint, model: &str) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shown_address_has_no_name_and_no_password() {
        for (url, shown) in [
            ("http://m:80/v1", "http://m:80/v1"),
            ("http://me:pw@m/v1", "http://m/v1"),
            ("https://me@m/v1", "https://m/v1"),
            ("http://me:p/w@m/v1", "http://m/v1"),
            ("http://me:p@w@m/v1", "http://m/v1"),
            ("me:pw@m", "m"),
        ] {
            assert_eq!(shown_address(url), shown);
        }
    }

    #[test]
    fn an_endpoint_prints_neither_its_key_nor_its_password() {
        let word = ModelEndpoint::new("http://me:pw@m/v1", "a-word");
        let held = ModelEndpoint::holding("http://me:pw@m/v1", "a-token");
        for at in [&word, &held] {
            let said = format!("{at:?}");
            assert_eq!(said, "ModelEndpoint { url: \"http://m/v1\", .. }");
        }
        assert_eq!((word.held(), held.held()), (None, Some("a-token")));
    }
}
