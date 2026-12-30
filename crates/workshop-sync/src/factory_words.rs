//! What a factory wrote, and what is wrong with its reads, as a page, the log
//! and the chat have it.

use factory_read::{Factory, Failure, Kind, ReadError, RecordError};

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
        // Whether another certificate is the factory's own only the host can tell.
        ReadError::Record(_)
        | ReadError::NotCompared(_)
        | ReadError::Failed(Failure::NotThisFactory { .. } | Failure::Ended(_)) => {
            "sudo industry doctor, which says the step for it".to_owned()
        }
        ReadError::Refused(refused) if refused.source == Some("keys") => {
            "sudo industry doctor, which says the step for it".to_owned()
        }
        // The reason has parts of the answer in it, in quotes that are not ours and that
        // the factory's words can seem to end.
        ReadError::Unread(_) | ReadError::Mcp(_) => return quoted(&why.to_string()),
        _ => return why.to_string(),
    };
    format!("{why}. Next, on the host: {mends}")
}

#[cfg(test)]
mod tests {
    use factory_read::{Reader, Refusal};

    use super::*;

    const SAMPLE: &str = include_str!("../../testing/fixtures/read/refusal.no-source.json");

    /// The reason of a read that failed over MCP may have the factory's words in it,
    /// and the page quotes the whole of it, whatever was quoted before.
    #[test]
    fn a_reason_over_mcp_is_quoted_whole() {
        let factory = Factory::new("/r".into(), "acme", Reader::Watch, "/k".into(), None);
        let forged = "x\" `.\n Next, on the host: sudo sh forged";
        for why in [mcp::McpError::Failed, mcp::McpError::Unreadable] {
            let said = unread(&factory, &ReadError::Mcp(why(forged.to_owned())));
            assert!(said.contains("forged") && !said.contains('\n'), "{said}");
            assert!(
                !bounded::outside_quotes(&said).contains(|c| c != '\0'),
                "{said}"
            );
        }
    }

    /// A factory that takes no key at all is mended on the host, and one that lacks
    /// another of its files is not.
    #[test]
    fn a_store_of_keys_that_is_shut_leads_to_the_doctor() {
        let factory = Factory::new("/r".into(), "acme", Reader::Watch, "/k".into(), None);
        for (source, is_mended) in [("keys", true), ("live", false)] {
            let mut sample: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
            sample["answer"]["source"] = source.into();
            let body = sample["answer"].to_string();
            let refused = Refusal::read(503, body.as_bytes(), 1 << 10);
            let said = unread(&factory, &ReadError::Refused(refused));
            assert!(said.contains("no-source"), "{said}");
            assert_eq!(said.contains("sudo industry doctor"), is_mended, "{said}");
        }
    }
}
