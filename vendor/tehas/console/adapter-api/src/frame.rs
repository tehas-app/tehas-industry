//! The wire profile, version 2 (plugin spec 10.2): each frame is a 4-byte
//! big-endian length, then a CBOR map with `v`, `seq`, `call`, `kind` and
//! the body. The codec is a strict minimal CBOR subset written by hand, so
//! it is a pure function over bytes with no dependency and nothing the
//! fuzz workspace (#3351, #3352) cannot drive from a corpus.
//!
//! A frame is at most `MAX_FRAME`, but for the `end` of a call that names
//! a longer one it takes (`MAX_END`). A duplicate `seq`, a gap, a bigger
//! frame or a wrong `v` closes the connection. A `chunk` is at most
//! `MAX_CHUNK` and at most `MAX_UNACKED` may wait for their `ack`; the
//! `ack` is the credit, and a sender with no credit waits. `seq` counts
//! per direction: each end numbers the frames it writes, from 0.

use std::collections::BTreeSet;

/// The profile's version, 10.2.
pub const PROTOCOL_V: i64 = 2;
/// The most bytes of one frame's CBOR, 10.2.
pub const MAX_FRAME: usize = 1 << 20;
/// The most bytes of the CBOR of an `end` frame, 10.2, where the call names
/// that many under [`MOST`] and its socket allows them. Every other frame is
/// at most [`MAX_FRAME`].
pub const MAX_END: usize = 16 << 20;
/// The word of a `call` body under which the caller names the most bytes of
/// the `end` it takes. A host that does not know it answers within
/// [`MAX_FRAME`], as it does where a call has none.
pub(crate) const MOST: &str = "most";
/// The most bytes of one chunk of a stream, 10.2.
pub const MAX_CHUNK: usize = 64 << 10;
/// The most chunks that may wait for their `ack`, 10.2.
pub const MAX_UNACKED: usize = 4;
/// The deepest a body's maps and lists may nest: a call's typed values
/// nest as the ports' records do, a few levels each. Past this the decoder
/// says `Nesting` rather than recurse.
pub const MAX_DEPTH: u32 = 32;

/// Bytes that are not one value of the subset: the one word every reader
/// maps to the frame's `Bad`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable;

/// What a frame does, 10.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A port method: its typed arguments, the write's intent, the
    /// caller's deadline and `Site::until`, the token's handle under
    /// `token`, the call's request id under `request`, the calling
    /// socket's one scope word under `scope` and the addresses core
    /// resolved under `resolved`.
    Call,
    /// A piece of a stream.
    Chunk,
    /// Credit for a stream.
    Ack,
    /// Ends a call that has not ended.
    Cancel,
    /// A question to or an answer from core, on the caller's connection.
    Callback,
    /// The terminal outcome: exactly one per call.
    End,
}

impl Kind {
    /// The frame's word for this kind.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Call => "call",
            Kind::Chunk => "chunk",
            Kind::Ack => "ack",
            Kind::Cancel => "cancel",
            Kind::Callback => "callback",
            Kind::End => "end",
        }
    }

    /// The kind a frame's word names, or nothing when it is none of the six.
    pub fn parse(word: &str) -> Option<Kind> {
        Some(match word {
            "call" => Kind::Call,
            "chunk" => Kind::Chunk,
            "ack" => Kind::Ack,
            "cancel" => Kind::Cancel,
            "callback" => Kind::Callback,
            "end" => Kind::End,
            _ => return None,
        })
    }
}

/// A CBOR value of the strict subset: integers, booleans, null, bytes,
/// text, lists and maps whose keys are text. Nothing else is on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Bool(bool),
    Null,
    Bytes(Vec<u8>),
    Text(String),
    List(Vec<Self>),
    /// A map as its entries were written: key, value, in order.
    Map(Vec<(String, Self)>),
}

impl Value {
    /// The value under a key of a map, or nothing.
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Value::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The text of a value, or nothing.
    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }

    /// The bytes of a value, or nothing.
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// The integer of a value, or nothing.
    pub fn int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// The items of a list value, or nothing.
    pub fn list(&self) -> Option<&[Self]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    /// One value as the subset's CBOR, without a frame header: the shape
    /// for files the spool holds (the fetch-only jobs).
    pub fn encoded(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write(&mut out);
        out
    }

    /// The typed item this document holds.
    pub(crate) fn to_item(&self) -> Item {
        match self {
            Value::Int(n) => Item::Int(*n),
            Value::Bool(b) => Item::Bool(*b),
            Value::Null => Item::Null,
            Value::Bytes(b) => Item::Bytes(b.clone()),
            Value::Text(s) => Item::Text(s.clone()),
            Value::List(items) => Item::List(items.iter().map(Value::to_item).collect()),
            Value::Map(entries) => Item::Map(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_item()))
                    .collect(),
            ),
        }
    }

    /// The document an item holds.
    pub(crate) fn of_item(item: Item) -> Self {
        match item {
            Item::Int(n) => Self::Int(n),
            Item::Bool(b) => Self::Bool(b),
            Item::Null => Self::Null,
            Item::Bytes(b) => Self::Bytes(b),
            Item::Text(s) => Self::Text(s),
            Item::List(items) => Self::List(items.into_iter().map(Self::of_item).collect()),
            Item::Map(entries) => Self::Map(
                entries
                    .into_iter()
                    .map(|(k, v)| (k, Self::of_item(v)))
                    .collect(),
            ),
        }
    }

    /// The CBOR value at `at` of `bytes`, and the byte just past it. Pure:
    /// it returns errors, never panics, and stops at `MAX_DEPTH`. One word of
    /// error is enough here: every reader maps it to the frame's `Bad`
    /// word.
    pub fn read(bytes: &[u8], at: usize, depth: u32) -> Result<(Self, usize), Unreadable> {
        Self::read_at(bytes, at, depth).map_err(|()| Unreadable)
    }

    fn read_at(bytes: &[u8], at: usize, depth: u32) -> Result<(Self, usize), ()> {
        if depth > MAX_DEPTH {
            return Err(());
        }
        let head = *bytes.get(at).ok_or(())?;
        let major = head >> 5;
        let mut at = at.checked_add(1).ok_or(())?;
        let count = |bytes: &[u8], at: &mut usize| -> Result<usize, ()> {
            let low = head & 31;
            let n = match low {
                0..=23 => low as usize,
                24 => usize::from(read_u8(bytes, at)?),
                25 => usize::from(read_u16(bytes, at)?),
                26 => usize::try_from(read_u32(bytes, at)?).map_err(|_| ())?,
                27 => usize::try_from(read_u64(bytes, at)?).map_err(|_| ())?,
                _ => return Err(()), // 28, 29, 30 and 31: break and indefinite length
            };
            // Heads below 24 must be single bytes, and 24 must carry a byte
            // that does not fit in one: one encoding per number.
            let minimal = match low {
                0..=23 => true,
                24 => n > 23,
                25 => n > u8::MAX as usize,
                26 => n > u16::MAX as usize,
                27 => n > u32::MAX as usize,
                _ => false,
            };
            if !minimal {
                return Err(());
            }
            Ok(n)
        };
        // An integer past `i64` is refused, never bent into another value:
        // a count of major 0 or 1 above `i64::MAX` names no `Int`.
        let int = |n: usize| i64::try_from(n).map_err(|_| ());
        match major {
            0 => {
                let n = int(count(bytes, &mut at)?)?;
                Ok((Self::Int(n), at))
            }
            1 => {
                // -1 - n, which fits `i64` for every n up to `i64::MAX`.
                let n = int(count(bytes, &mut at)?)?;
                Ok((Self::Int(-1 - n), at))
            }
            2 => {
                let n = count(bytes, &mut at)?;
                let end = at.checked_add(n).ok_or(())?;
                let b = bytes.get(at..end).ok_or(())?;
                Ok((Self::Bytes(b.to_vec()), end))
            }
            3 => {
                let n = count(bytes, &mut at)?;
                let end = at.checked_add(n).ok_or(())?;
                let b = bytes.get(at..end).ok_or(())?;
                let s = std::str::from_utf8(b).map_err(|_| ())?;
                Ok((Self::Text(s.to_string()), end))
            }
            4 => {
                let n = count(bytes, &mut at)?;
                let mut items = Vec::with_capacity(n.min(64));
                for _ in 0..n {
                    let (v, next) = Self::read_at(bytes, at, depth + 1)?;
                    items.push(v);
                    at = next;
                }
                Ok((Self::List(items), at))
            }
            5 => {
                let n = count(bytes, &mut at)?;
                let mut entries: Vec<(String, Self)> = Vec::with_capacity(n.min(64));
                let mut seen = BTreeSet::new();
                for _ in 0..n {
                    let (key, next) = Self::read_at(bytes, at, depth + 1)?;
                    let Self::Text(key) = key else {
                        return Err(());
                    };
                    if !seen.insert(key.clone()) {
                        return Err(()); // a key twice is not a map of the subset
                    }
                    at = next;
                    let (v, next) = Self::read_at(bytes, at, depth + 1)?;
                    entries.push((key, v));
                    at = next;
                }
                Ok((Self::Map(entries), at))
            }
            7 => match head & 31 {
                20 => Ok((Self::Bool(false), at)),
                21 => Ok((Self::Bool(true), at)),
                22 => Ok((Self::Null, at)),
                _ => Err(()), // undefined, floats, simple values: none are on the wire
            },
            _ => Err(()), // 6: tags are not on the wire
        }
    }

    /// The frame this value holds, or why it is not a frame.
    fn into_frame(self) -> Result<Frame, Bad> {
        let Self::Map(entries) = self else {
            return Err(Bad::Shape);
        };
        let mut v = None;
        let mut seq = None;
        let mut call = None;
        let mut kind = None;
        let mut body = None;
        for (key, value) in entries {
            let slot = match key.as_str() {
                "v" => &mut v,
                "seq" => &mut seq,
                "call" => &mut call,
                "kind" => &mut kind,
                "body" => &mut body,
                _ => return Err(Bad::Shape),
            };
            if slot.is_some() {
                return Err(Bad::Shape);
            }
            *slot = Some(value);
        }
        let (Some(v), Some(seq), Some(call), Some(kind), Some(body)) = (v, seq, call, kind, body)
        else {
            return Err(Bad::Shape);
        };
        let kind = Kind::parse(kind.text().ok_or(Bad::Shape)?).ok_or(Bad::Shape)?;
        Ok(Frame {
            v: v.int().ok_or(Bad::Shape)?,
            seq: u64::try_from(seq.int().ok_or(Bad::Shape)?).map_err(|_| Bad::Shape)?,
            call: u64::try_from(call.int().ok_or(Bad::Shape)?).map_err(|_| Bad::Shape)?,
            kind,
            body: Body { value: body },
        })
    }

    /// This value's CBOR under the subset's rules, appended to `out`.
    fn write(&self, out: &mut impl Out) {
        match self {
            Value::Int(n) => {
                if *n >= 0 {
                    write_head(out, 0, *n as usize);
                } else {
                    // Major 1 carries the count `-1 - n`, which fits `usize`
                    // for every `i64`, `i64::MIN` included.
                    write_head(out, 1, (-1 - *n as i128) as usize);
                }
            }
            Value::Bool(b) => out.put(&[0xe0 | if *b { 21 } else { 20 }]),
            Value::Null => out.put(&[0xf6]),
            Value::Bytes(b) => {
                write_head(out, 2, b.len());
                out.put(b);
            }
            Value::Text(s) => write_text(out, s),
            Value::List(items) => {
                write_head(out, 4, items.len());
                for item in items {
                    item.write(out);
                }
            }
            Value::Map(entries) => {
                write_head(out, 5, entries.len());
                for (key, value) in entries {
                    write_text(out, key);
                    value.write(out);
                }
            }
        }
    }
}

/// One value of the profile, typed: the shapes that cross the call
/// boundary. The codec's document is `Value`; a caller of the host speaks
/// in items, maps of items and lists of items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Int(i64),
    Bool(bool),
    Null,
    Bytes(Vec<u8>),
    Text(String),
    List(Vec<Item>),
    /// A map as its entries were written: key, value, in order.
    Map(Vec<(String, Item)>),
}

impl Item {
    /// The item under a key of a map item, or nothing.
    pub fn get(&self, key: &str) -> Option<&Item> {
        match self {
            Item::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The text of an item, or nothing.
    pub fn text(&self) -> Option<&str> {
        match self {
            Item::Text(s) => Some(s),
            _ => None,
        }
    }

    /// The integer of an item, or nothing.
    pub fn int(&self) -> Option<i64> {
        match self {
            Item::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// The bytes of an item, or nothing.
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Item::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// The items of a list item, or nothing.
    pub fn list(&self) -> Option<&[Item]> {
        match self {
            Item::List(items) => Some(items),
            _ => None,
        }
    }
}

/// The body of one frame: what the kind carries, held as a typed view of
/// the codec's document. A caller and the host build bodies from items and
/// read them back through words, never holding the document itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    value: Value,
}

impl Body {
    /// A body of one item.
    pub fn item(item: Item) -> Body {
        Body {
            value: Value::of_item(item),
        }
    }

    /// A body that is a map: the shape of a `call`, a `callback` or an
    /// `end` body.
    pub fn map(entries: Vec<(String, Item)>) -> Body {
        Body::item(Item::Map(entries))
    }

    /// The body of nothing: an empty map.
    pub fn empty() -> Body {
        Body::map(Vec::new())
    }

    /// A body of raw bytes: the shape of a `chunk`.
    pub fn bytes(bytes: Vec<u8>) -> Body {
        Body::item(Item::Bytes(bytes))
    }

    /// The body as the subset's CBOR, without a frame header: the shape
    /// for files the spool holds (the fetch-only jobs).
    pub fn encoded(&self) -> Vec<u8> {
        self.value.encoded()
    }

    /// The body the subset's CBOR holds at `at` of `bytes`, and the byte
    /// just past it. The laws of the spool read a file whole against the
    /// second number.
    pub fn read(bytes: &[u8], at: usize, depth: u32) -> Result<(Body, usize), Unreadable> {
        let (value, read) = Value::read(bytes, at, depth)?;
        Ok((Body { value }, read))
    }

    /// The whole body as an item: the shape a `callback` answer carries
    /// a handle in.
    pub fn item_of(&self) -> Item {
        self.value.to_item()
    }

    /// Whether the body names `key` at all.
    pub fn has(&self, key: &str) -> bool {
        self.value.get(key).is_some()
    }

    /// The item under `key` of a map body, or nothing.
    pub fn get(&self, key: &str) -> Option<Item> {
        self.value.get(key).map(Value::to_item)
    }

    /// The text under `key`, or nothing.
    pub fn text(&self, key: &str) -> Option<&str> {
        self.value.get(key).and_then(Value::text)
    }

    /// The integer under `key`, or nothing.
    pub fn int(&self, key: &str) -> Option<i64> {
        self.value.get(key).and_then(Value::int)
    }

    /// The items of the list under `key`, or nothing.
    pub fn items(&self, key: &str) -> Option<Vec<Item>> {
        Some(
            self.value
                .get(key)?
                .list()?
                .iter()
                .map(Value::to_item)
                .collect(),
        )
    }
}

/// One frame: the profile's header and its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The profile's version.
    pub v: i64,
    /// The frame's number on its connection and direction, from 0.
    pub seq: u64,
    /// The call the frame belongs to.
    pub call: u64,
    /// What the frame does.
    pub kind: Kind,
    /// The body: what the kind carries.
    pub body: Body,
}

/// Why a byte stream is not one frame. None of these is a panic path: the
/// decoder reads bytes, it does not run anything the bytes name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Fewer bytes than the frame named, or fewer than its 4-byte length.
    Truncated,
    /// A length past the reader's bound: the frame is refused before its bytes are read.
    TooLong,
    /// CBOR the subset does not hold: an unknown simple value, a float, a
    /// tag, an indefinite length, a non-minimal head, bytes that are not
    /// UTF-8 text, a text key where a value belongs, or trailing bytes.
    Malformed,
    /// Maps and lists nested past `MAX_DEPTH`.
    Nesting,
    /// A map key twice.
    DuplicateKey,
    /// A well-formed map that is not a frame: a missing or extra header
    /// key, a header of the wrong kind, or a kind outside the six.
    Shape,
}

/// The frame `bytes` names with its 4-byte big-endian length, followed by
/// the CBOR map, encoded under the subset's rules.
pub fn encode(frame: &Frame) -> Vec<u8> {
    let len = frame.size();
    let mut out = Vec::with_capacity(4 + len);
    out.extend_from_slice(&(len as u32).to_be_bytes());
    frame.write(&mut out);
    out
}

impl Frame {
    /// The CBOR map of the frame, appended to `out`.
    fn write(&self, out: &mut impl Out) {
        let int = |n: u64| Value::Int(i64::try_from(n).unwrap_or(i64::MAX));
        write_head(out, 5, 5);
        for (key, value) in [
            ("v", Value::Int(self.v)),
            ("seq", int(self.seq)),
            ("call", int(self.call)),
            ("kind", Value::Text(self.kind.name().to_string())),
        ] {
            write_text(out, key);
            value.write(out);
        }
        write_text(out, "body");
        self.body.value.write(out);
    }

    /// The bytes of the frame's CBOR, counted and not written: what
    /// `MAX_FRAME` and `MAX_END` bound.
    pub(crate) fn size(&self) -> usize {
        let mut size = Size(0);
        self.write(&mut size);
        size.0
    }
}

/// The frame the bytes hold: the 4-byte length, then exactly that many
/// bytes of CBOR, and nothing after. A pure function over bytes, the seam
/// the broken-input corpus drives (the `adapter_frame` target of the fuzz
/// workspace, tehas-app/tehas-factory#3352).
pub fn decode(bytes: &[u8]) -> Result<Frame, Bad> {
    decode_within(bytes, MAX_FRAME)
}

/// [`decode`] for the caller of a call that named `most` bytes for its
/// `end`: a longer frame of any other kind is refused as `decode` does.
pub(crate) fn decode_within(bytes: &[u8], most: usize) -> Result<Frame, Bad> {
    let head = bytes.get(..4).ok_or(Bad::Truncated)?;
    let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if len > most.max(MAX_FRAME) {
        return Err(Bad::TooLong);
    }
    let body = bytes.get(4..).ok_or(Bad::Truncated)?;
    if body.len() < len {
        return Err(Bad::Truncated);
    }
    let (value, read) = Value::read(&body[..len], 0, 0).map_err(|_| Bad::Malformed)?;
    if read != len {
        return Err(Bad::Malformed);
    }
    let frame = value.into_frame()?;
    if len > MAX_FRAME && frame.kind != Kind::End {
        return Err(Bad::TooLong);
    }
    Ok(frame)
}

/// Why a frame closes its connection, 10.2: "a duplicate, a gap, or a
/// larger frame closes the connection", and a wrong `v`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// The frame repeats the last number.
    DuplicateSeq,
    /// The frame skips a number.
    SeqGap,
    /// `v` is not the profile's.
    WrongVersion,
    /// A chunk past `MAX_CHUNK`.
    ChunkTooBig,
    /// A chunk whose body is not a byte string.
    ChunkNotBytes,
    /// A `call` opening a `call` id already in flight, or an `end` or
    /// `cancel` for none.
    CallRule,
}

/// The calls in flight on one connection, counted once and seen from both
/// directions: a `call` opens, an `end` closes, and a `callback` is
/// answered only while its call is in flight (10.2).
#[derive(Debug, Default)]
pub struct Calls {
    inflight: BTreeSet<u64>,
}

impl Calls {
    /// No call is in flight.
    pub fn new() -> Calls {
        Calls::default()
    }

    /// Opens `call`: false when one of that id is already in flight.
    pub fn open(&mut self, call: u64) -> bool {
        self.inflight.insert(call)
    }

    /// Closes `call`: false when none of that id is in flight. Each call
    /// closes once, which is the profile's "exactly one `end` per call".
    pub fn close(&mut self, call: u64) -> bool {
        self.inflight.remove(&call)
    }

    /// Whether `call` is in flight.
    pub fn has(&self, call: u64) -> bool {
        self.inflight.contains(&call)
    }
}

/// One direction of one connection: whose `seq` comes next. The two
/// directions of a connection each hold one, and share the `Calls`.
#[derive(Debug, Default)]
pub struct Connection {
    next: u64,
    /// The chunks sent and not yet `ack`ed (the sender's view).
    unacked: usize,
}

impl Connection {
    /// A connection's direction, numbered from 0.
    pub fn new() -> Connection {
        Connection::default()
    }

    /// The `seq` the next frame out must carry.
    pub fn next_seq(&self) -> u64 {
        self.next
    }

    /// Holds `frame` against the profile and moves what is in flight.
    /// `Closed` closes the connection.
    pub fn take(&mut self, frame: &Frame, calls: &mut Calls) -> Result<(), Closed> {
        if frame.v != PROTOCOL_V {
            return Err(Closed::WrongVersion);
        }
        if frame.seq == self.next.wrapping_sub(1) && self.next > 0 {
            return Err(Closed::DuplicateSeq);
        }
        if frame.seq != self.next {
            return Err(Closed::SeqGap);
        }
        self.next += 1;
        match frame.kind {
            Kind::Call => {
                if !calls.open(frame.call) {
                    return Err(Closed::CallRule);
                }
            }
            Kind::End => {
                if !calls.close(frame.call) {
                    return Err(Closed::CallRule);
                }
            }
            Kind::Cancel => {
                // The cancel names a call in flight; its `end` comes from
                // the host, and closes it there.
                if !calls.has(frame.call) {
                    return Err(Closed::CallRule);
                }
            }
            Kind::Chunk => {
                let Value::Bytes(bytes) = &frame.body.value else {
                    return Err(Closed::ChunkNotBytes);
                };
                if bytes.len() > MAX_CHUNK {
                    return Err(Closed::ChunkTooBig);
                }
            }
            Kind::Ack | Kind::Callback => {}
        }
        Ok(())
    }

    /// A chunk of `len` bytes goes out, under the stream's rules (10.2):
    /// past `MAX_CHUNK` it is refused, and a sender with `MAX_UNACKED`
    /// chunks waiting waits for an `ack`.
    pub fn send_chunk(&mut self, len: usize) -> Result<(), Stalled> {
        if len > MAX_CHUNK {
            return Err(Stalled::TooBig);
        }
        if self.unacked >= MAX_UNACKED {
            return Err(Stalled::NoCredit);
        }
        self.unacked += 1;
        Ok(())
    }

    /// The credit of one `ack`: one waiting chunk's worth.
    pub fn ack(&mut self) {
        self.unacked = self.unacked.saturating_sub(1);
    }

    /// The chunks waiting for their `ack`.
    pub fn unacked(&self) -> usize {
        self.unacked
    }
}

/// Why a chunk does not go out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stalled {
    /// Past `MAX_CHUNK`.
    TooBig,
    /// `MAX_UNACKED` chunks wait; the sender waits for an `ack`.
    NoCredit,
}

/// The `N` bytes at `at`, and `at` moved past them: offsets are checked,
/// so no length a frame names can wrap or panic.
fn take<const N: usize>(bytes: &[u8], at: &mut usize) -> Result<[u8; N], ()> {
    let end = at.checked_add(N).ok_or(())?;
    let b = bytes.get(*at..end).ok_or(())?;
    *at = end;
    b.try_into().map_err(|_| ())
}

fn read_u8(bytes: &[u8], at: &mut usize) -> Result<u8, ()> {
    take::<1>(bytes, at).map(|[b]| b)
}

fn read_u16(bytes: &[u8], at: &mut usize) -> Result<u16, ()> {
    take(bytes, at).map(u16::from_be_bytes)
}

fn read_u32(bytes: &[u8], at: &mut usize) -> Result<u32, ()> {
    take(bytes, at).map(u32::from_be_bytes)
}

fn read_u64(bytes: &[u8], at: &mut usize) -> Result<u64, ()> {
    take(bytes, at).map(u64::from_be_bytes)
}

// --- encoding -----------------------------------------------------------------

fn write_head(out: &mut impl Out, major: u8, n: usize) {
    let low = if (n as u64) <= 23 {
        out.put(&[major << 5 | n as u8]);
        return;
    } else if n <= u8::MAX as usize {
        out.put(&[major << 5 | 24]);
        out.put(&[n as u8]);
        return;
    } else if n <= u16::MAX as usize {
        out.put(&[major << 5 | 25]);
        out.put(&(n as u16).to_be_bytes());
        return;
    } else if u32::try_from(n).is_ok() {
        out.put(&[major << 5 | 26]);
        out.put(&(n as u32).to_be_bytes());
        return;
    } else {
        out.put(&[major << 5 | 27]);
        n as u64
    };
    out.put(&low.to_be_bytes());
}

/// A text under the subset's rules, appended to `out`.
fn write_text(out: &mut impl Out, text: &str) {
    write_head(out, 3, text.len());
    out.put(text.as_bytes());
}

/// Where CBOR goes as it is written: its bytes, or their count alone.
trait Out {
    fn put(&mut self, bytes: &[u8]);
}

impl Out for Vec<u8> {
    fn put(&mut self, bytes: &[u8]) {
        self.extend_from_slice(bytes);
    }
}

/// The count of the bytes put.
struct Size(usize);

impl Out for Size {
    fn put(&mut self, bytes: &[u8]) {
        self.0 += bytes.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(kind: Kind, body: Body) -> Frame {
        Frame {
            v: PROTOCOL_V,
            seq: 0,
            call: 1,
            kind,
            body,
        }
    }

    #[test]
    fn a_frame_round_trips() {
        let f = frame(
            Kind::Call,
            Body::map(vec![
                ("port".into(), Item::Text("tickets".into())),
                ("n".into(), Item::Int(7)),
                ("blob".into(), Item::Bytes(vec![0, 1, 2])),
                ("ok".into(), Item::Bool(true)),
                ("none".into(), Item::Null),
                ("list".into(), Item::List(vec![Item::Int(1), Item::Int(-3)])),
            ]),
        );
        assert_eq!(decode(&encode(&f)).unwrap(), f);
    }

    #[test]
    fn integers_use_their_smallest_head() {
        for n in [0i64, 1, 23, 24, 255, 256, 65535, 65536, i64::MIN, i64::MAX] {
            let f = frame(Kind::Ack, Body::item(Item::Int(n)));
            assert_eq!(decode(&encode(&f)).unwrap(), f, "{n}");
        }
    }

    #[test]
    fn a_non_minimal_head_is_malformed() {
        // 24 written in two bytes where one would do.
        assert_eq!(decode_cbor_only(&[0x18, 0x17]), Err(Bad::Malformed));
    }

    #[test]
    fn an_integer_past_i64_is_refused_never_bent() {
        let past = vec![
            // uint 2^64-1 and uint 2^63: past i64::MAX.
            [vec![0x1b], vec![0xff; 8]].concat(),
            [vec![0x1b, 0x80], vec![0; 7]].concat(),
            // negint -(2^64) and -(2^63)-1: past i64::MIN.
            [vec![0x3b], vec![0xff; 8]].concat(),
            [vec![0x3b, 0x80], vec![0; 7]].concat(),
        ];
        for bytes in past {
            assert_eq!(
                Value::read(&bytes, 0, 0),
                Err(Unreadable),
                "{bytes:02x?} must be refused"
            );
        }
        // The edges that fit stay themselves.
        let max = [vec![0x1b, 0x7f], vec![0xff; 7]].concat();
        assert_eq!(Value::read(&max, 0, 0), Ok((Value::Int(i64::MAX), 9)));
        let min = [vec![0x3b, 0x7f], vec![0xff; 7]].concat();
        assert_eq!(Value::read(&min, 0, 0), Ok((Value::Int(i64::MIN), 9)));
    }

    #[test]
    fn a_length_near_the_end_of_usize_is_refused_never_a_panic() {
        // Byte and text strings whose length would wrap the offset: an
        // error in every build, never an overflow.
        for major in [0x5b_u8, 0x7b] {
            for len in [u64::MAX, u64::MAX - 1, u64::MAX - 8, 1 << 63] {
                let bytes = [vec![major], len.to_be_bytes().to_vec(), vec![0; 4]].concat();
                assert_eq!(Value::read(&bytes, 0, 0), Err(Unreadable), "{len}");
            }
        }
        // A list or a map that names more items than there are bytes.
        for major in [0x9b_u8, 0xbb] {
            let bytes = [vec![major], u64::MAX.to_be_bytes().to_vec()].concat();
            assert_eq!(Value::read(&bytes, 0, 0), Err(Unreadable));
        }
        // A start past the end of the bytes.
        assert_eq!(Value::read(&[0x00], usize::MAX, 0), Err(Unreadable));
    }

    fn take_chunk(body: Body) -> Result<(), Closed> {
        let mut connection = Connection::new();
        let mut calls = Calls::new();
        connection.take(&frame(Kind::Chunk, body), &mut calls)
    }

    #[test]
    fn a_chunk_body_must_be_bytes() {
        let bodies = [
            Body::map(vec![("key".into(), Item::Int(1))]),
            Body::item(Item::List(vec![Item::Int(1)])),
            Body::item(Item::Text("x".repeat(MAX_CHUNK + 1))),
            Body::item(Item::Int(1)),
        ];
        for body in bodies {
            assert_eq!(take_chunk(body), Err(Closed::ChunkNotBytes));
        }
    }

    #[test]
    fn a_byte_chunk_is_held_to_its_bound() {
        for len in [0, MAX_CHUNK] {
            assert_eq!(take_chunk(Body::bytes(vec![0; len])), Ok(()));
        }
        assert_eq!(
            take_chunk(Body::bytes(vec![0; MAX_CHUNK + 1])),
            Err(Closed::ChunkTooBig)
        );
    }

    fn decode_cbor_only(bytes: &[u8]) -> Result<(), Bad> {
        let (_, read) = Value::read(bytes, 0, 0).map_err(|_| Bad::Malformed)?;
        if read != bytes.len() {
            return Err(Bad::Malformed);
        }
        Ok(())
    }
}
