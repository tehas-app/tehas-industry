//! What the answers are read by: a field that is there must be of its kind.
//! A null is none of them, a list is no object, and a word is a text. The
//! errors name the kind that was wanted and quote no text.

use serde::de::{DeserializeOwned, Error, IntoDeserializer};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

/// An object read as `T`. A plain `T` would read from a list too, by the
/// place of each item.
pub(crate) struct Object<T>(pub T);

impl<'de, T: DeserializeOwned> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let fields = Map::<String, Value>::deserialize(d)?;
        serde_json::from_value(Value::Object(fields))
            .map(Object)
            .map_err(D::Error::custom)
    }
}

/// A field that may be left out, and reads when it is there.
pub(crate) fn given<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// The same for an object.
pub(crate) fn given_object<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    object(d).map(Some)
}

/// An object that must be there.
pub(crate) fn object<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<T, D::Error> {
    Object::deserialize(d).map(|o| o.0)
}

/// A list of objects that must be there.
pub(crate) fn objects<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    let items = Vec::<Object<T>>::deserialize(d)?;
    Ok(items.into_iter().map(|o| o.0).collect())
}

/// One word of a list of words. An enum alone would read from an object
/// too, by its first key.
pub(crate) fn word<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<T, D::Error> {
    let word = String::deserialize(d)?;
    T::deserialize(IntoDeserializer::<D::Error>::into_deserializer(word))
}

/// A text that says something.
pub(crate) struct Filled(pub String);

impl<'de> Deserialize<'de> for Filled {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        if text.is_empty() {
            return Err(D::Error::custom("an empty text"));
        }
        Ok(Filled(text))
    }
}
