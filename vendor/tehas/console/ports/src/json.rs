//! The strict JSON of the credential edge and the mint, written twice by
//! hand: ports take no JSON library, so no parser here ever keeps the
//! last of a name that came twice. The reader moved from the host's
//! mint path (`adapter/src/egress/config/mint.rs`) as it stood: a key
//! twice, a lone surrogate or a trailing byte refuses the whole answer.
//! The writer is for values the edge builds itself, never for an answer
//! read back: [`Word::Bool`] and [`Word::Number::Other`] are the
//! reader's losses, and a shape the edge holds says which one it has.

/// The answer's shape, kept as it came: an object by its entries in
/// order, duplicates and all. The answer is read by [`read`] alone, the
/// host having no JSON library of its own to keep the last of a name
/// that came twice and read such an answer as a whole one. The shape is
/// no `Debug` either: the bytes of a body read as this reach no line,
/// and a refused answer names only the host's own cause. The host's
/// answer path reads a persisted read's answer with the same reader.
#[derive(Clone)]
pub enum Word {
    /// An object: its entries in the order they came, a name twice and all.
    Object(Vec<(String, Word)>),
    /// A list of values.
    Array(Vec<Word>),
    /// Text.
    Text(String),
    /// A number as the contract takes one.
    Number(Number),
    /// A JSON `true` or `false`: no part of the contract's answer is a
    /// bool, so which one came makes no difference and is not kept.
    Bool,
    /// A JSON `null`.
    Null,
}

/// A JSON number as the contract takes one: the `id` is a positive
/// integer, and nothing else a number can be is anyone's id, token or
/// level.
#[derive(Clone)]
pub enum Number {
    /// A positive integer that fits.
    Pos(u64),
    /// Zero, written `0`: no id, but a count may be it. A `-0` or a `0.0`
    /// is [`Number::Other`].
    Zero,
    /// Any other number, which is no id.
    Other,
}

/// The deepest nesting an answer may reach: past it the reader gives
/// up rather than recurse, so no body spends the host's stack.
const DEPTH_MAX: usize = 32;

/// Read the whole body as one answer, or nothing: bytes that do not
/// read whole, that trail, that nest past [`DEPTH_MAX`], that carry an
/// unescaped control byte or a cut escape are no answer at all. The
/// mint reads its answer with it; the host's answer path reads a
/// persisted read's answer with it; the credential edge reads every
/// answer of a call with it.
pub fn read(body: &[u8]) -> Option<Word> {
    let mut at = Reading { body, at: 0 };
    let value = at.value(0)?;
    at.spaces();
    (at.at == at.body.len()).then_some(value)
}

/// The shape as one line of JSON, the bytes [`read`] would take back.
/// For values the edge builds: the reader keeps no bool and no number
/// that is no positive integer, so neither is anyone's to write, and
/// [`Word::Bool`] writes `true` and [`Word::Number::Other`] `0`.
pub fn write(word: &Word) -> Vec<u8> {
    let mut out = Vec::new();
    emit(word, &mut out);
    out
}

fn emit(word: &Word, out: &mut Vec<u8>) {
    match word {
        Word::Object(entries) => {
            out.push(b'{');
            for (n, (k, v)) in entries.iter().enumerate() {
                if n > 0 {
                    out.push(b',');
                }
                emit_text(k, out);
                out.push(b':');
                emit(v, out);
            }
            out.push(b'}');
        }
        Word::Array(items) => {
            out.push(b'[');
            for (n, v) in items.iter().enumerate() {
                if n > 0 {
                    out.push(b',');
                }
                emit(v, out);
            }
            out.push(b']');
        }
        Word::Text(t) => emit_text(t, out),
        Word::Number(Number::Pos(n)) => out.extend_from_slice(n.to_string().as_bytes()),
        Word::Number(Number::Zero | Number::Other) => out.push(b'0'),
        Word::Bool => out.extend_from_slice(b"true"),
        Word::Null => out.extend_from_slice(b"null"),
    }
}

/// Text between quotes: a quote, a backslash and the control bytes are
/// escaped; all else goes as it is.
fn emit_text(text: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    for c in text.chars() {
        match c {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes());
            }
            c => {
                let mut b = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            }
        }
    }
    out.push(b'"');
}

struct Reading<'a> {
    body: &'a [u8],
    at: usize,
}

impl Reading<'_> {
    fn spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.body.get(self.at).copied()
    }

    /// Whether the bytes here are `text` exactly: a literal's word, a
    /// brace, a bracket, a colon. The reading moves past them when they
    /// are, and nowhere when they are not.
    fn word(&mut self, text: &str) -> Option<()> {
        self.body.get(self.at..self.at + text.len())?;
        if self.body[self.at..self.at + text.len()] != *text.as_bytes() {
            return None;
        }
        self.at += text.len();
        Some(())
    }

    fn value(&mut self, depth: usize) -> Option<Word> {
        if depth > DEPTH_MAX {
            return None;
        }
        self.spaces();
        match self.peek()? {
            b'{' => self.items(true, depth),
            b'[' => self.items(false, depth),
            b'"' => self.string().map(Word::Text),
            b't' => {
                self.word("true")?;
                Some(Word::Bool)
            }
            b'f' => {
                self.word("false")?;
                Some(Word::Bool)
            }
            b'n' => {
                self.word("null")?;
                Some(Word::Null)
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }

    /// An object's or an array's items: an object's entries are kept in
    /// the order they came, a name that comes twice and all, which is
    /// what makes a duplicate refuse rather than read as the one it
    /// repeats.
    fn items(&mut self, object: bool, depth: usize) -> Option<Word> {
        self.word(if object { "{" } else { "[" })?;
        self.spaces();
        if self.peek() == Some(if object { b'}' } else { b']' }) {
            self.at += 1;
            return Some(if object {
                Word::Object(Vec::new())
            } else {
                Word::Array(Vec::new())
            });
        }
        let mut entries: Vec<(String, Word)> = Vec::new();
        let mut items: Vec<Word> = Vec::new();
        loop {
            self.spaces();
            let (key, value);
            if object {
                key = Some(self.string()?);
                self.spaces();
                self.word(":")?;
            } else {
                key = None;
            }
            value = self.value(depth + 1)?;
            match key {
                Some(key) => entries.push((key, value)),
                None => items.push(value),
            }
            self.spaces();
            match self.peek()? {
                b',' => self.at += 1,
                end if Some(end) == Some(if object { b'}' } else { b']' }) => {
                    self.at += 1;
                    return Some(if object {
                        Word::Object(entries)
                    } else {
                        Word::Array(items)
                    });
                }
                _ => return None,
            }
        }
    }

    /// A string: quotes, escapes read, no unescaped control byte, and
    /// the bytes between whole UTF-8 or nothing at all.
    fn string(&mut self) -> Option<String> {
        self.word("\"")?;
        let mut text = String::new();
        loop {
            let b = self.peek()?;
            self.at += 1;
            match b {
                b'"' => return Some(text),
                b'\\' => {
                    let mark = self.peek()?;
                    self.at += 1;
                    match mark {
                        b'"' | b'\\' | b'/' => text.push(mark as char),
                        b'b' => text.push('\u{8}'),
                        b'f' => text.push('\u{c}'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => text.push(self.escaped()?),
                        _ => return None,
                    }
                }
                _ if b < 0x20 => return None,
                _ => {
                    self.at -= 1;
                    let start = self.at;
                    while matches!(self.peek(), Some(b) if b != b'"' && b != b'\\' && b >= 0x20) {
                        self.at += 1;
                    }
                    text.push_str(std::str::from_utf8(&self.body[start..self.at]).ok()?);
                }
            }
        }
    }

    /// A `\uXXXX`, and a low surrogate beside a high one: a lone
    /// surrogate is no character, and an answer that carries one is no
    /// answer.
    fn escaped(&mut self) -> Option<char> {
        let high = self.hex4()?;
        if !(0xD800..=0xDBFF).contains(&high) {
            return char::from_u32(high as u32);
        }
        self.word("\\u")?;
        let low = self.hex4()?;
        if !(0xDC00..=0xDFFF).contains(&low) {
            return None;
        }
        char::from_u32(0x1_0000 + ((high as u32 - 0xD800) << 10) + (low as u32 - 0xDC00))
    }

    fn hex4(&mut self) -> Option<u16> {
        let part = self.body.get(self.at..self.at + 4)?;
        let mut value: u16 = 0;
        for &b in part {
            let digit = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return None,
            };
            value = value * 16 + u16::from(digit);
        }
        self.at += 4;
        Some(value)
    }

    /// A number, read by its grammar: `0` or a digit run without a
    /// leading zero, an optional fraction and an optional exponent. A
    /// number with neither is the contract's `id` when it is positive
    /// and fits, and `Zero` when it is `0`; any other number is `Other`,
    /// which is no id.
    fn number(&mut self) -> Option<Word> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek()? {
            b'0' => self.at += 1,
            b'1'..=b'9' => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.at += 1;
                }
            }
            _ => return None,
        }
        let mut whole = self.body[start..self.at].iter().all(u8::is_ascii_digit);
        if self.peek() == Some(b'.') {
            self.at += 1;
            let digits = self.at;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
            // A marker with no digit after it is no number at all, and
            // a number with a fraction is no whole one: neither reads
            // as the contract's `id`.
            if self.at == digits {
                return None;
            }
            whole = false;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            let digits = self.at;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
            if self.at == digits {
                return None;
            }
            whole = false;
        }
        let text = std::str::from_utf8(&self.body[start..self.at]).ok()?;
        match (whole, text.parse::<u64>()) {
            (true, Ok(0)) => Some(Word::Number(Number::Zero)),
            (true, Ok(value)) => Some(Word::Number(Number::Pos(value))),
            _ => Some(Word::Number(Number::Other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{read, write, Number, Word};

    #[test]
    fn a_key_twice_is_kept_for_the_reader_of_the_answer_to_refuse() {
        // The reader keeps a name that came twice, both times, in
        // order: folding it away would let an answer pass as a whole
        // one. The checks beside it (the mint's, and the edge's) are
        // what refuse an answer with a name twice.
        let word = read(br#"{"token":"a","token":"b"}"#).expect("the answer reads");
        match word {
            Word::Object(entries) => {
                let names: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
                assert_eq!(names, ["token", "token"], "both came, in order");
            }
            _ => panic!("no object"),
        }
        assert!(read(br#"{"token":"a"}"#).is_some());
    }

    #[test]
    fn a_lone_surrogate_or_a_trailing_byte_refuses_the_answer() {
        assert!(read(br#"{"t":"\ud800"}"#).is_none());
        assert!(read(b"{\"t\":\"\\ud800\\udc00\"}").is_some());
        assert!(read(br#"{"t":"a"} x"#).is_none());
        assert!(read(br#"{"t":"a"}"#).is_some());
        // A control byte unescaped, and a cut escape, are no answer.
        let control = format!("{{\"t\":\"a{}b\"}}", char::from(7));
        assert!(read(control.as_bytes()).is_none());
        assert!(read(br#"{"t":"\u12"}"#).is_none());
        // Nesting past the depth gives up rather than recurse.
        let deep = format!("{}x{}", "[".repeat(40), "]".repeat(40));
        assert!(read(deep.as_bytes()).is_none());
    }

    #[test]
    fn a_zero_is_told_from_every_other_number_that_is_no_id() {
        let of = |text: &str| match read(text.as_bytes()) {
            Some(Word::Number(Number::Pos(_))) => "an id",
            Some(Word::Number(Number::Zero)) => "zero",
            Some(Word::Number(Number::Other)) => "other",
            _ => "no number",
        };
        assert_eq!([of("0"), of("1")], ["zero", "an id"]);
        for text in ["-0", "0.0", "0e1", "-1", "1.0", "1e3"] {
            assert_eq!(of(text), "other", "{text}");
        }
        assert_eq!(of("18446744073709551615"), "an id");
        assert_eq!(of("18446744073709551616"), "other");
        assert_eq!(of("00"), "no number");
        assert_eq!(write(&Word::Number(Number::Zero)), b"0");
    }

    #[test]
    fn the_writer_writes_what_the_reader_took() {
        let body = br#"{"a":"x","b":7,"c":{"d":[true,null,"q\"]"]}}"#;
        let word = read(body).expect("the answer reads");
        assert!(matches!(word, Word::Object(_)), "an object");
        let again = read(&write(&word)).expect("the line the writer makes reads");
        match again {
            Word::Object(entries) => {
                let names: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
                assert_eq!(names, ["a", "b", "c"], "the entries came in order");
            }
            _ => panic!("no object"),
        }
        // Text with a quote, a backslash and a control byte survives the
        // turn; a number reads as the contract takes it.
        let text = Word::Text("a\"\n\\b\u{1}".to_string());
        assert!(matches!(read(&write(&text)), Some(Word::Text(t)) if t == "a\"\n\\b\u{1}"));
        assert!(matches!(
            read(&write(&Word::Number(Number::Pos(42)))),
            Some(Word::Number(Number::Pos(42)))
        ));
    }
}
