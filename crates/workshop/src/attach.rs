//! Files attached to a message in the ticket chat (#970). Each is read to
//! text on the server and kept in the person's own chat, for the assistant
//! to read with the message. Nothing of a file goes to the logbook.
//!
//! A document is read here, in Rust. An image goes to a vision model when
//! one is set, and to OCR when there is none or it does not answer. A file
//! that cannot be read is refused with a reason: no half-read file is kept.

use std::io::{Cursor, Read as _};
use std::time::Duration;

use base64::Engine as _;
use model_client::{Message, Part, Tool};
use serde_json::json;

use workshop_sync::ticket_chat::Fut;

/// The largest file, as sent.
pub const FILE_MAX: usize = 10 << 20;
/// The most files on one message.
pub const FILES_MAX: usize = 5;
/// The most bytes of files on one message.
pub const FILES_TOTAL: usize = 20 << 20;
/// The characters of a file's text kept for the assistant. Five files at
/// this are about 40k tokens, inside the workshop model's window.
pub const TEXT_MAX: usize = 30_000;
/// The most a part of an Office or OpenDocument file may unpack to. A file
/// that says it unpacks to more is refused, so a small zip cannot fill the
/// workshop's memory.
const UNPACKED_MAX: u64 = 64 << 20;
/// The longest OCR may take on one image.
const OCR_WAIT: Duration = Duration::from_secs(60);
/// The longest a vision model may take on one image.
pub const VISION_WAIT: Duration = Duration::from_secs(90);

/// The extensions the chat box takes, as its file input's `accept`. The
/// page checks a file against it before sending; the server checks again.
pub const ACCEPT: &[&str] = &[
    ".txt",
    ".md",
    ".markdown",
    ".csv",
    ".tsv",
    ".json",
    ".yaml",
    ".yml",
    ".toml",
    ".xml",
    ".html",
    ".htm",
    ".log",
    ".ini",
    ".conf",
    ".diff",
    ".patch",
    ".sql",
    ".sh",
    ".rs",
    ".py",
    ".js",
    ".ts",
    ".go",
    ".java",
    ".c",
    ".h",
    ".cpp",
    ".pdf",
    ".docx",
    ".xlsx",
    ".xlsm",
    ".xls",
    ".ods",
    ".pptx",
    ".odt",
    ".odp",
    ".rtf",
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".webp",
];

/// What a file is, from its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Plain,
    Pdf,
    Word,
    Slides,
    OpenDocument,
    Sheet,
    Rtf,
    Image(&'static str),
}

impl Format {
    /// The file's kind in plain words, as its chip says it.
    pub fn kind(self) -> &'static str {
        match self {
            Format::Plain => "text",
            Format::Pdf => "PDF",
            Format::Word => "Word",
            Format::Slides => "slides",
            Format::OpenDocument => "OpenDocument",
            Format::Sheet => "spreadsheet",
            Format::Rtf => "RTF",
            Format::Image(_) => "image",
        }
    }
}

/// The format of a file named `name`, or None for one the chat does not
/// take.
pub fn format_of(name: &str) -> Option<Format> {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e)?;
    if !ACCEPT.iter().any(|a| a[1..] == *ext) {
        return None;
    }
    Some(match ext {
        "pdf" => Format::Pdf,
        "docx" => Format::Word,
        "pptx" => Format::Slides,
        "odt" | "odp" => Format::OpenDocument,
        "xlsx" | "xlsm" | "xls" | "ods" => Format::Sheet,
        "rtf" => Format::Rtf,
        "png" => Format::Image("image/png"),
        "jpg" | "jpeg" => Format::Image("image/jpeg"),
        "gif" => Format::Image("image/gif"),
        "webp" => Format::Image("image/webp"),
        _ => Format::Plain,
    })
}

/// A file's name as it is kept and shown: its last path part, without
/// control characters, at most 120 characters. None when nothing is left.
pub fn clean_name(name: &str) -> Option<String> {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last.chars().filter(|c| !c.is_control()).take(120).collect();
    let clean = clean.trim().to_owned();
    (!clean.is_empty()).then_some(clean)
}

/// Whether `bytes` start as an image of `mime` does, so a file named
/// `.png` that is something else is refused.
pub fn image_matches(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "image/webp" => bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

/// The text of a document, cut to [`TEXT_MAX`]. An image is not read here:
/// see [`Images`]. Slow and CPU bound for a large PDF, so the caller runs
/// it off the server's threads.
pub fn read_document(format: Format, bytes: &[u8]) -> Result<String, String> {
    let text = match format {
        Format::Plain => plain(bytes)?,
        Format::Pdf => pdf(bytes)?,
        Format::Word => word(bytes)?,
        Format::Slides => slides(bytes)?,
        Format::OpenDocument => open_document(bytes)?,
        Format::Sheet => sheet(bytes)?,
        Format::Rtf => rtf(&plain(bytes).unwrap_or_else(|_| latin1(bytes)))?,
        Format::Image(_) => return Err("an image is not a document".to_owned()),
    };
    let text = tidy(&text);
    if text.is_empty() {
        return Err(match format {
            Format::Pdf => "has no text to read: a scanned PDF can be sent as images".to_owned(),
            _ => "has no text to read".to_owned(),
        });
    }
    Ok(cut(&text))
}

/// `text` cut to [`TEXT_MAX`] characters, saying so when it was.
pub fn cut(text: &str) -> String {
    let total = text.chars().count();
    if total <= TEXT_MAX {
        return text.to_owned();
    }
    let kept: String = text.chars().take(TEXT_MAX).collect();
    format!("{kept}\n[The rest is cut: the file's text has {total} characters.]")
}

/// Lines without trailing blanks, and no more than one empty line in a row.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut empty = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            empty += 1;
            if empty > 1 {
                continue;
            }
        } else {
            empty = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_owned()
}

fn plain(bytes: &[u8]) -> Result<String, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if bytes.contains(&0) {
        return Err("is not text".to_owned());
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| "is not UTF-8 text".to_owned())
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn pdf(bytes: &[u8]) -> Result<String, String> {
    // The reader panics on some broken files; a panic is a refusal here.
    std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes))
        .map_err(|_| "could not be read as a PDF".to_owned())?
        .map_err(|_| "could not be read as a PDF".to_owned())
}

/// The archive of an Office or OpenDocument file, refused when a part says
/// it unpacks past [`UNPACKED_MAX`].
fn archive(bytes: &[u8]) -> Result<zip::ZipArchive<Cursor<&[u8]>>, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "is not a zip archive")?;
    let mut total: u64 = 0;
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(|_| "is a broken archive")?;
        total = total.saturating_add(f.size());
    }
    if total > UNPACKED_MAX {
        return Err("unpacks to too much".to_owned());
    }
    Ok(z)
}

fn part(z: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>, String> {
    let f = z.by_name(name).map_err(|_| format!("has no {name}"))?;
    let mut out = Vec::new();
    f.take(UNPACKED_MAX)
        .read_to_end(&mut out)
        .map_err(|_| format!("has a broken {name}"))?;
    Ok(out)
}

/// The elements an XML reader turns into text: where text is taken (None:
/// everywhere), and which elements end a paragraph, break a line or tab.
struct Marks<'a> {
    text_in: Option<&'a str>,
    paragraphs: &'a [&'a str],
    breaks: &'a [&'a str],
    tabs: &'a [&'a str],
    spaces: &'a [&'a str],
}

/// The text of an XML part, by local names, so `w:t`, `a:t` and `text:p`
/// read the same way.
fn xml_text(xml: &[u8], m: &Marks<'_>) -> Result<String, String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut out = String::new();
    let mut inside = 0usize;
    loop {
        let event = r.read_event_into(&mut buf).map_err(|_| "has broken XML")?;
        match event {
            Event::Start(e) => {
                let name = e.local_name();
                let name: &str = name.as_ref();
                if m.text_in == Some(name) {
                    inside += 1;
                }
            }
            Event::Empty(e) => {
                let name = e.local_name();
                let name: &str = name.as_ref();
                if m.breaks.contains(&name) {
                    out.push('\n');
                } else if m.tabs.contains(&name) {
                    out.push('\t');
                } else if m.spaces.contains(&name) {
                    out.push(' ');
                } else if m.paragraphs.contains(&name) {
                    out.push('\n');
                }
            }
            Event::End(e) => {
                let name = e.local_name();
                let name: &str = name.as_ref();
                if m.text_in == Some(name) {
                    inside = inside.saturating_sub(1);
                }
                if m.paragraphs.contains(&name) {
                    out.push('\n');
                }
            }
            Event::Text(t) if m.text_in.is_none() || inside > 0 => {
                out.push_str(&t.xml10_content());
            }
            Event::CData(t) if m.text_in.is_none() || inside > 0 => {
                out.push_str(&t);
            }
            Event::GeneralRef(e) if m.text_in.is_none() || inside > 0 => {
                if let Ok(Some(c)) = e.resolve_char_ref() {
                    out.push(c);
                } else {
                    out.push_str(match &*e {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    });
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn word(bytes: &[u8]) -> Result<String, String> {
    let mut z = archive(bytes)?;
    let xml = part(&mut z, "word/document.xml")?;
    xml_text(
        &xml,
        &Marks {
            text_in: Some("t"),
            paragraphs: &["p"],
            breaks: &["br", "cr"],
            tabs: &["tab"],
            spaces: &[],
        },
    )
}

fn slides(bytes: &[u8]) -> Result<String, String> {
    let mut z = archive(bytes)?;
    // ppt/slides/slide1.xml, slide2.xml...: in their number's order.
    let mut numbered: Vec<(u32, String)> = z
        .file_names()
        .filter_map(|n| {
            let n = n.ok()?;
            let rest = n.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?;
            Some((rest.parse().ok()?, n.into_owned()))
        })
        .collect();
    numbered.sort();
    if numbered.is_empty() {
        return Err("has no slides".to_owned());
    }
    let mut out = String::new();
    for (n, name) in numbered {
        let xml = part(&mut z, &name)?;
        let text = xml_text(
            &xml,
            &Marks {
                text_in: Some("t"),
                paragraphs: &["p"],
                breaks: &["br"],
                tabs: &[],
                spaces: &[],
            },
        )?;
        out.push_str(&format!("## Slide {n}\n{}\n\n", text.trim()));
    }
    Ok(out)
}

fn open_document(bytes: &[u8]) -> Result<String, String> {
    let mut z = archive(bytes)?;
    let xml = part(&mut z, "content.xml")?;
    xml_text(
        &xml,
        &Marks {
            text_in: None,
            paragraphs: &["p", "h"],
            breaks: &["line-break"],
            tabs: &["tab"],
            spaces: &["s"],
        },
    )
}

fn sheet(bytes: &[u8]) -> Result<String, String> {
    use calamine::Reader as _;
    if bytes.starts_with(b"PK") {
        // An xlsx or ods: the same check on what it unpacks to.
        archive(bytes)?;
    }
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes))
        .map_err(|_| "could not be read as a spreadsheet")?;
    let mut out = String::new();
    for name in book.sheet_names() {
        let Ok(range) = book.worksheet_range(&name) else {
            continue;
        };
        out.push_str(&format!("## Sheet: {name}\n"));
        for row in range.rows() {
            let cells: Vec<String> = row.iter().map(|c| c.to_string()).collect();
            let used = cells
                .iter()
                .rposition(|c| !c.is_empty())
                .map_or(0, |i| i + 1);
            if used > 0 {
                out.push_str(&cells[..used].join("\t"));
                out.push('\n');
            }
        }
        out.push('\n');
    }
    Ok(out)
}

/// The words of an RTF document: control words that mean a break or a tab
/// become one, groups that hold no text (fonts, colours, pictures, `{\*`)
/// are skipped, and hex and Unicode escapes become their characters.
fn rtf(src: &str) -> Result<String, String> {
    if !src.trim_start().starts_with("{\\rtf") {
        return Err("is not RTF".to_owned());
    }
    const SKIP: &[&str] = &[
        "fonttbl",
        "colortbl",
        "stylesheet",
        "info",
        "pict",
        "header",
        "footer",
        "listtable",
        "listoverridetable",
        "rsidtbl",
        "generator",
        "themedata",
        "datastore",
        "latentstyles",
    ];
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::new();
    // For each open group, whether its text is skipped.
    let mut skipped = vec![false];
    let mut skip_next = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let skipping = *skipped.last().unwrap_or(&false);
        match c {
            '{' => {
                skipped.push(skipping);
                i += 1;
            }
            '}' => {
                skipped.pop();
                if skipped.is_empty() {
                    break;
                }
                i += 1;
            }
            '\\' => {
                i += 1;
                let Some(&n) = chars.get(i) else { break };
                if n == '\\' || n == '{' || n == '}' {
                    if !skipping {
                        out.push(n);
                    }
                    i += 1;
                } else if n == '*' {
                    if let Some(s) = skipped.last_mut() {
                        *s = true;
                    }
                    i += 1;
                } else if n == '\'' {
                    let hex: String = chars.iter().skip(i + 1).take(2).collect();
                    if let Ok(b) = u8::from_str_radix(&hex, 16)
                        && !skipping
                    {
                        if skip_next > 0 {
                            skip_next -= 1;
                        } else {
                            out.push(char::from(b));
                        }
                    }
                    i += 3;
                } else if n.is_ascii_alphabetic() {
                    let start = i;
                    while i < chars.len() && chars[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word: String = chars[start..i].iter().collect();
                    let num_start = i;
                    if i < chars.len() && chars[i] == '-' {
                        i += 1;
                    }
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    let num: Option<i32> =
                        chars[num_start..i].iter().collect::<String>().parse().ok();
                    if i < chars.len() && chars[i] == ' ' {
                        i += 1;
                    }
                    if SKIP.contains(&word.as_str()) {
                        if let Some(s) = skipped.last_mut() {
                            *s = true;
                        }
                    } else if !skipping {
                        match word.as_str() {
                            "par" | "line" | "sect" | "page" | "row" => out.push('\n'),
                            "tab" | "cell" => out.push('\t'),
                            "u" => {
                                if let Some(n) = num {
                                    let code = if n < 0 { n + 65536 } else { n };
                                    if let Some(ch) =
                                        u32::try_from(code).ok().and_then(char::from_u32)
                                    {
                                        out.push(ch);
                                    }
                                    skip_next = 1;
                                }
                            }
                            _ => {}
                        }
                    }
                } else {
                    i += 1;
                }
            }
            '\r' | '\n' => i += 1,
            _ => {
                if !skipping {
                    if skip_next > 0 {
                        skip_next -= 1;
                    } else {
                        out.push(c);
                    }
                }
                i += 1;
            }
        }
    }
    Ok(out)
}

/// One way to read an image to text. A trait, so tests can stand in.
pub trait See: Send + Sync {
    fn see<'a>(&'a self, mime: &'a str, bytes: &'a [u8]) -> Fut<'a, String>;
}

/// What the vision model is asked about an image.
const VISION_ASK: &str = "A person attached this image to a chat about a software ticket. \
     Write out every piece of text in it exactly, then describe what it shows in a few plain \
     sentences: what kind of image it is, and anything in it that matters for a bug report or \
     a feature request. Answer with the text and the description only.";

/// A vision model through the workshop's relay.
pub struct Vision(pub model_client::Gateway);

impl See for Vision {
    fn see<'a>(&'a self, mime: &'a str, bytes: &'a [u8]) -> Fut<'a, String> {
        Box::pin(async move {
            use model_client::Model as _;
            let url = format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            );
            let messages = [Message::UserContent(vec![
                Part::Text(VISION_ASK.to_owned()),
                Part::ImageUrl(url),
            ])];
            let tools: [Tool; 0] = [];
            let answer = self
                .0
                .ask(&messages, &tools)
                .await
                .map_err(|_| "the vision model did not answer".to_owned())?;
            match answer.text {
                Some(t) if !answer.cut && !t.trim().is_empty() => Ok(t.trim().to_owned()),
                _ => Err("the vision model gave no answer".to_owned()),
            }
        })
    }
}

/// OCR with tesseract, in the workshop's container.
pub struct Ocr {
    pub program: String,
}

impl Default for Ocr {
    fn default() -> Ocr {
        Ocr {
            program: "tesseract".to_owned(),
        }
    }
}

impl See for Ocr {
    fn see<'a>(&'a self, _mime: &'a str, bytes: &'a [u8]) -> Fut<'a, String> {
        Box::pin(async move {
            use tokio::io::AsyncWriteExt as _;
            let mut child = tokio::process::Command::from(bounded::program(&self.program))
                .args(["stdin", "stdout"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|_| "OCR is not installed here".to_owned())?;
            let mut stdin = child.stdin.take().ok_or("OCR did not start")?;
            let input = bytes.to_vec();
            let feed = tokio::spawn(async move {
                let _ = stdin.write_all(&input).await;
            });
            let out = tokio::time::timeout(OCR_WAIT, child.wait_with_output())
                .await
                .map_err(|_| "OCR took too long".to_owned())?
                .map_err(|_| "OCR failed".to_owned())?;
            let _ = feed.await;
            if !out.status.success() {
                return Err("OCR could not read the image".to_owned());
            }
            let text = tidy(&String::from_utf8_lossy(&out.stdout));
            if text.is_empty() {
                return Err("OCR found no text in the image".to_owned());
            }
            Ok(text)
        })
    }
}

/// How images are read: the vision model when there is one, OCR after it.
pub struct Images {
    pub vision: Option<Box<dyn See>>,
    pub ocr: Box<dyn See>,
}

impl Images {
    /// The image's text and how it was read, `"vision"` or `"ocr"`.
    pub async fn read(&self, mime: &str, bytes: &[u8]) -> Result<(String, &'static str), String> {
        let mut why = None;
        if let Some(v) = &self.vision {
            match v.see(mime, bytes).await {
                Ok(t) => return Ok((cut(&t), "vision")),
                Err(e) => why = Some(e),
            }
        }
        match self.ocr.see(mime, bytes).await {
            Ok(t) => Ok((cut(&t), "ocr")),
            Err(e) => Err(match why {
                Some(v) => format!("could not be read: {v}, and {e}"),
                None => format!("could not be read: {e}"),
            }),
        }
    }
}

/// A file as a chat row keeps it, in the row's text.
pub fn row_text(name: &str, format: Format, size: usize, how: &str, text: &str) -> String {
    json!({
        "name": name,
        "kind": format.kind(),
        "size": size,
        "how": how,
        "text": text,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page tells the browser these limits and checks a file against them
    /// before it is sent; what it draws is the Interface's copy of them, so
    /// the two must say the same.
    #[test]
    fn the_page_draws_the_limits_the_server_holds() {
        use crate::ui::ticket_parts as page;
        assert_eq!(page::ACCEPT, ACCEPT);
        assert_eq!(page::FILE_MAX, FILE_MAX);
        assert_eq!(page::FILES_MAX, FILES_MAX);
        assert_eq!(page::FILES_TOTAL, FILES_TOTAL);
    }

    #[test]
    fn a_file_is_known_by_its_extension_only_from_the_list() {
        assert_eq!(format_of("notes.MD"), Some(Format::Plain));
        assert_eq!(format_of("a.b.pdf"), Some(Format::Pdf));
        assert_eq!(format_of("x.xls"), Some(Format::Sheet));
        assert_eq!(format_of("shot.JPEG"), Some(Format::Image("image/jpeg")));
        assert_eq!(format_of("setup.exe"), None);
        assert_eq!(format_of("noextension"), None);
        assert_eq!(format_of(".pdf"), Some(Format::Pdf));
    }

    #[test]
    fn a_name_keeps_its_last_part_without_control_characters() {
        assert_eq!(
            clean_name("../../etc/pass\u{7}wd.txt").as_deref(),
            Some("passwd.txt")
        );
        assert_eq!(clean_name("C:\\Users\\me\\a.pdf").as_deref(), Some("a.pdf"));
        assert_eq!(clean_name("dir/"), None);
        assert_eq!(clean_name(&"x".repeat(300)).map(|n| n.len()), Some(120));
    }

    #[test]
    fn an_image_must_start_as_its_kind_does() {
        assert!(image_matches("image/png", b"\x89PNG\r\n\x1a\nrest"));
        assert!(!image_matches("image/png", b"GIF89a"));
        assert!(image_matches("image/webp", b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(image_matches("image/jpeg", &[0xff, 0xd8, 0xff, 0xe0]));
    }

    #[test]
    fn plain_text_must_be_utf8_and_loses_its_bom() {
        assert_eq!(
            read_document(Format::Plain, b"\xef\xbb\xbfhello\n").unwrap(),
            "hello"
        );
        assert!(read_document(Format::Plain, b"\xff\xfeh\0i\0").is_err());
        assert_eq!(
            read_document(Format::Plain, b"   \n\n").unwrap_err(),
            "has no text to read"
        );
    }

    #[test]
    fn a_long_text_is_cut_and_says_so() {
        let t = cut(&"é".repeat(TEXT_MAX + 5));
        assert!(t.starts_with(&"é".repeat(TEXT_MAX)));
        assert!(t.ends_with(&format!("has {} characters.]", TEXT_MAX + 5)));
        assert_eq!(cut("short"), "short");
    }

    #[test]
    fn rtf_reads_its_words_and_skips_its_tables() {
        let src = r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\colortbl;\red0\green0\blue0;}{\*\generator Writer;}\f0 Hello \b world\b0\par Caf\'e9 and \u8364? euro\tab end}";
        assert_eq!(
            read_document(Format::Rtf, src.as_bytes()).unwrap(),
            "Hello world\nCafé and € euro\tend"
        );
        assert!(read_document(Format::Rtf, b"plain").is_err());
    }

    #[test]
    fn a_broken_document_is_refused() {
        assert!(read_document(Format::Pdf, b"%PDF-1.4 nothing").is_err());
        assert!(read_document(Format::Word, b"PK not really").is_err());
        assert!(read_document(Format::Sheet, b"not a sheet").is_err());
        assert!(read_document(Format::Slides, b"").is_err());
    }

    struct Fixed(Result<&'static str, &'static str>);
    impl See for Fixed {
        fn see<'a>(&'a self, _: &'a str, _: &'a [u8]) -> Fut<'a, String> {
            let r = self.0.map(str::to_owned).map_err(str::to_owned);
            Box::pin(async move { r })
        }
    }

    #[tokio::test]
    async fn an_image_goes_to_vision_first_then_ocr() {
        let both = Images {
            vision: Some(Box::new(Fixed(Ok("a login form")))),
            ocr: Box::new(Fixed(Ok("Sign in"))),
        };
        assert_eq!(
            both.read("image/png", b"").await.unwrap(),
            ("a login form".to_owned(), "vision")
        );
        let fallback = Images {
            vision: Some(Box::new(Fixed(Err("the vision model did not answer")))),
            ocr: Box::new(Fixed(Ok("Sign in"))),
        };
        assert_eq!(
            fallback.read("image/png", b"").await.unwrap(),
            ("Sign in".to_owned(), "ocr")
        );
        let none = Images {
            vision: None,
            ocr: Box::new(Fixed(Err("OCR found no text in the image"))),
        };
        assert_eq!(
            none.read("image/png", b"").await.unwrap_err(),
            "could not be read: OCR found no text in the image"
        );
        let neither = Images {
            vision: Some(Box::new(Fixed(Err("the vision model did not answer")))),
            ocr: Box::new(Fixed(Err("OCR is not installed here"))),
        };
        assert_eq!(
            neither.read("image/png", b"").await.unwrap_err(),
            "could not be read: the vision model did not answer, and OCR is not installed here"
        );
    }
}
