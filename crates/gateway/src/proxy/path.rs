//! What may stand after `/v1/` in a pool path. The path goes on as the
//! caller wrote it, so it is judged and never rewritten.

/// Whether `rest` names one place under `/v1` for every reader, whether it
/// takes the path raw or decodes it once or twice. The path is judged as
/// decoded once: it is UTF-8 with no control character, no backslash and no
/// percent sign left, and no part of it is empty, `.` or `..`. A part is
/// read up to a `;`, a `?` or a `#`, where some readers cut it, and without
/// the spaces around it. One plain slash may end the path.
pub(super) fn is_plain(rest: &str) -> bool {
    let body = rest.strip_suffix('/').unwrap_or(rest);
    let Some(read) = decoded(body.as_bytes()).and_then(|b| String::from_utf8(b).ok()) else {
        return false;
    };
    !read.contains(|c: char| c.is_control() || matches!(c, '%' | '\\'))
        && read.split('/').all(|part| {
            let name = part.split([';', '?', '#']).next().unwrap_or_default();
            !matches!(name.trim(), "" | "." | "..")
        })
}

/// `raw` with each escape decoded once, or None where a percent sign does
/// not begin one.
fn decoded(raw: &[u8]) -> Option<Vec<u8>> {
    let digit = |b: &u8| char::from(*b).to_digit(16);
    let mut out = Vec::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((first, after)) = rest.split_first() {
        rest = after;
        if *first != b'%' {
            out.push(*first);
            continue;
        }
        let [high, low, after @ ..] = rest else {
            return None;
        };
        out.push(u8::try_from(digit(high)? * 16 + digit(low)?).ok()?);
        rest = after;
    }
    Some(out)
}
