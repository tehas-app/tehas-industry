//! What a factory wrote, and what is wrong with its reads, as a page, the log
//! and the chat have it.

use factory_read::{Factory, Kind, ReadError, RecordError};

/// The most characters of a factory's text that is kept or shown.
const MOST: usize = 300;

/// `words` to keep: their start, with no secret's shape in it.
pub(crate) fn kept(words: &str) -> String {
    let words = redact::mask(words.trim());
    match words.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}...", &words[..end]),
        None => words.to_string(),
    }
}

/// `words`, which a factory wrote, on one line and in quotes that they cannot
/// close, so nothing in them reads as ours or as another factory's.
pub(crate) fn quoted(words: &str) -> String {
    bounded::quoted(&kept(words))
}

/// Why a read of `factory` failed, with the command that mends it where there is
/// one.
pub(crate) fn unread(factory: &Factory, why: &ReadError) -> String {
    let name = factory.name();
    let mends = match why {
        ReadError::Record(RecordError::Missing) => format!("sudo industry read first {name}"),
        ReadError::NoPin => format!("sudo industry read learn {name}"),
        ReadError::Key(_) => format!("sudo industry read keys {name}"),
        ReadError::Refused(refused)
            if matches!(refused.kind, Kind::NoKey | Kind::KeyEnded | Kind::NoRight) =>
        {
            format!("sudo industry read keys {name}")
        }
        ReadError::Record(_) | ReadError::NotCompared(_) => {
            "sudo industry doctor, which says the step for it".to_owned()
        }
        _ => return why.to_string(),
    };
    format!("{why}. Next, on the host: {mends}")
}
