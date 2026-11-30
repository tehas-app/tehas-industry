use std::fmt;

/// A value that must never be printed: a token, a key, a password. `Debug`
/// shows `Secret(..)`, so a struct that holds one can derive `Debug`. It has
/// no `Display` and no serializer; [`Secret::expose`] is the one way to the
/// value, and its callers are the places that send it.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    /// Holds `value`.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value, for the one place that sends it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}
