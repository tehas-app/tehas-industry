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

/// Equal when the values are. Every byte is compared, so the time does not
/// say where two values differ, though it says whether their lengths do. A key a
/// caller presents is checked with `settings::secrets::same`, which hides
/// the length too; this is for holders that derive `PartialEq`.
impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0.as_bytes(), other.0.as_bytes());
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
    }
}

impl Eq for Secret {}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}
