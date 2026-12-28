//! What a body may say.

use messages::{ANSWER_MAX, Body, DoneWhen, Id, Kind, NOTE_MAX, REQUEST_MAX, Refusal, check_body};

/// A body of `kind` with this text.
fn body(kind: Kind, text: &str) -> Body {
    let text = text.to_owned();
    match kind {
        Kind::Note => Body::Note { text },
        Kind::Request => Body::Request {
            text,
            done: DoneWhen::Released,
            express: false,
        },
        Kind::Answer => Body::Answer {
            request: Id(1),
            text,
        },
    }
}

fn longest(kind: Kind) -> usize {
    match kind {
        Kind::Note => NOTE_MAX,
        Kind::Request => REQUEST_MAX,
        Kind::Answer => ANSWER_MAX,
    }
}

#[test]
fn a_kind_takes_its_own_body_alone() {
    for kind in Kind::ALL {
        for other in Kind::ALL {
            let want = if kind == other {
                Ok(())
            } else {
                Err(Refusal::WrongBody)
            };
            assert_eq!(
                check_body(kind, &body(other, "a flag for the port")),
                want,
                "{kind:?} with a body of {other:?}"
            );
        }
    }
}

#[test]
fn a_body_needs_text() {
    for kind in Kind::ALL {
        for text in ["", " ", "\n\t \n"] {
            assert_eq!(
                check_body(kind, &body(kind, text)),
                Err(Refusal::Empty),
                "{kind:?} {text:?}"
            );
        }
    }
}

#[test]
fn a_text_is_as_long_as_its_kind_may_be() {
    assert_eq!((NOTE_MAX, REQUEST_MAX), (2_000, 16_000));
    for kind in Kind::ALL {
        let most = longest(kind);
        // Two bytes each: the limit counts characters.
        let just = "\u{e4}".repeat(most);
        assert_eq!(check_body(kind, &body(kind, &just)), Ok(()), "{kind:?}");
        assert_eq!(
            check_body(kind, &body(kind, &format!("{just}\u{e4}"))),
            Err(Refusal::TooLong(most)),
            "{kind:?}"
        );
    }
}

#[test]
fn a_token_in_the_text_is_refused() {
    for prefix in redact::host_prefixes() {
        let text = format!(
            "the port needs this:\n{prefix}{}\n",
            "MadeUp0Tok3n".repeat(3)
        );
        for kind in Kind::ALL {
            assert_eq!(
                check_body(kind, &body(kind, &text)),
                Err(Refusal::HoldsSecret),
                "{kind:?} {prefix}"
            );
        }
    }
}

#[test]
fn a_persons_plain_words_are_taken() {
    for line in redact::plain_lines() {
        assert_eq!(
            check_body(Kind::Note, &body(Kind::Note, &line)),
            Ok(()),
            "{line:?}"
        );
    }
}
