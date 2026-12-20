//! The rows file: which repositories have a host, written whole and
//! renamed into place by root (DS2, 3.4). [`Rows::read`] reads once and
//! answers a refusal in plain words: a file that does not read stops the
//! program before it opens a socket of any row, and `sites` re-reads it
//! only when its version has changed.

use std::net::IpAddr;
use std::path::Path;

use serde::Deserialize;

/// The rows file of a host.
pub const ROWS: &str = "/etc/industry/adapter/rows.json";

/// The place of a row whose sockets are on the host itself.
const HOST: &str = "host";

/// The one file version this reader takes.
const API: u32 = 1;

/// The rows as the file gives them.
#[derive(Debug, Clone)]
pub(crate) struct Rows {
    /// The gateway's listener: the name the row hosts answer, and the
    /// addresses root resolved for it, which the seam lends the host so
    /// it needs no lookup of its own.
    pub(crate) listener: Option<Listener>,
    /// The rows a program beside this file can reach, in the file's order.
    pub(crate) rows: Vec<Row>,
}

/// The gateway's listener.
#[derive(Debug, Clone)]
pub(crate) struct Listener {
    /// The name the listener answers.
    pub(crate) name: String,
    /// The addresses of that name, as root wrote them.
    pub(crate) addresses: Vec<IpAddr>,
}

/// One row: one repository a program reaches through the adapter.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    /// The row's id: eight lower case hex digits, the start of the
    /// sha256 of `<place>/<owner>/<name>`. It names the row's folder
    /// under the tehas state folder, where its sockets are. The place
    /// itself is the writer's: the reader only refuses a word that is
    /// neither.
    pub(crate) id: String,
    /// The repository, `owner/name`.
    pub(crate) repository: String,
}

impl Rows {
    /// Read the file once. Err, in plain words for the caller to show:
    /// the file does not read. Unknown keys are refused: the file is
    /// written whole by root, so a key this reader does not know says a
    /// newer world wrote it, and half a read is not a read.
    ///
    /// A file with a row of the host is the machine's. The gateway finds
    /// the workshop's rows in it too, but their sockets are in the
    /// container, so they are checked and left out: a program of the host
    /// hears that no row names the repository, and does not wait on a
    /// socket that never comes. The container's own file has its rows alone.
    pub fn read(path: &Path) -> Result<Rows, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("the rows file {} does not read: {e}", path.display()))?;
        let file: File = serde_json::from_str(&text)
            .map_err(|e| format!("the rows file {} does not read: {e}", path.display()))?;
        if file.api != API {
            return Err(format!(
                "the rows file {} names api {}, which this reader does not know (it takes {API})",
                path.display(),
                file.api
            ));
        }
        let machine = file.rows.iter().any(|row| row.place == HOST);
        let mut rows = Vec::with_capacity(file.rows.len());
        let mut ids: Vec<&str> = Vec::with_capacity(file.rows.len());
        for (at, row) in file.rows.iter().enumerate() {
            if !is_row_id(&row.id) {
                return Err(format!(
                    "the rows file {}: row {at} names id {:?}, which is not eight lower case hex digits",
                    path.display(),
                    row.id
                ));
            }
            if !is_place(&row.place) {
                return Err(format!(
                    "the rows file {}: row {at} names place {:?}, which is neither host nor workshop",
                    path.display(),
                    row.place
                ));
            }
            if !is_repository(&row.repository) {
                return Err(format!(
                    "the rows file {}: row {at} names repository {:?}, which is no owner/name",
                    path.display(),
                    row.repository
                ));
            }
            if ids.contains(&row.id.as_str()) {
                return Err(format!(
                    "the rows file {}: row {at} repeats the id {}, which two rows may not share",
                    path.display(),
                    row.id
                ));
            }
            ids.push(row.id.as_str());
            if machine && row.place != HOST {
                continue;
            }
            rows.push(Row {
                id: row.id.clone(),
                repository: row.repository.clone(),
            });
        }
        Ok(Rows {
            listener: file.listener.map(|l| Listener {
                name: l.name,
                addresses: l.addresses,
            }),
            rows,
        })
    }
}

/// Whether `id` is eight lower case hex digits.
fn is_row_id(id: &str) -> bool {
    id.len() == 8
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `place` is one of the two places.
fn is_place(place: &str) -> bool {
    place == HOST || place == "workshop"
}

/// Whether `repository` is an `owner/name` of the plain words a repository
/// goes by. The setting's own rule owns the name; this only refuses what
/// could never be one.
fn is_repository(repository: &str) -> bool {
    match repository.split_once('/') {
        Some((owner, name)) => {
            !owner.is_empty()
                && !name.is_empty()
                && !owner.contains('/')
                && owner
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        }
        None => false,
    }
}

/// The file as it stands on the host. `deny_unknown_fields` is the
/// refusal of unknown keys; the keys the seam reads nothing from stand
/// named and unread, so the file can be the one file root writes for the
/// gateway and the seam alike.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    api: u32,
    #[serde(default)]
    listener: Option<ListenerFile>,
    #[serde(rename = "credential", default)]
    _credential: Option<String>,
    #[serde(rename = "client", default)]
    _client: Option<String>,
    #[serde(default)]
    #[serde(rename = "also")]
    _also: Option<Vec<String>>,
    #[serde(rename = "factories", default)]
    _factories: Option<Vec<FactoryFile>>,
    rows: Vec<RowFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListenerFile {
    name: String,
    #[serde(rename = "port", default)]
    _port: Option<u16>,
    addresses: Vec<IpAddr>,
    #[serde(default)]
    #[serde(rename = "spki")]
    _spki: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowFile {
    id: String,
    place: String,
    repository: String,
    #[serde(rename = "spki", default)]
    _spki: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryFile {
    #[serde(rename = "factory")]
    _factory: String,
    #[serde(rename = "spki", default)]
    _spki: Vec<String>,
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Rows, is_repository, is_row_id};

    /// The file written to a folder of its own, for a read.
    fn read(text: &str) -> Result<Rows, String> {
        // Each test's own file: no two reads share a version.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("p0b-rows-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the folder");
        let path = dir.join("rows.json");
        std::fs::write(&path, text).expect("the file");
        let read = Rows::read(Path::new(&path));
        let _ = std::fs::remove_dir_all(&dir);
        read
    }

    /// The whole host file reads: the listener, and the host's rows. The
    /// workshop's row is checked and left out.
    #[test]
    fn the_whole_file_reads_to_rows_and_the_listener() {
        let rows = read(
            r#"{"api": 1,
                "listener": {"name": "adapter.industry.internal", "port": 8481,
                             "addresses": ["192.0.2.1"], "spki": ["0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"]},
                "credential": "aaaaaaaa",
                "client": "bbbbbbbb",
                "also": ["acme/release"],
                "rows": [{"id": "1234abcd", "place": "host", "repository": "acme/web", "spki": []},
                         {"id": "deadbeef", "place": "workshop", "repository": "acme/api"}],
                "factories": [{"factory": "acme-web", "spki": []}]}"#,
        )
        .expect("the file reads");
        let listener = rows.listener.expect("the listener");
        assert_eq!(listener.name, "adapter.industry.internal");
        assert_eq!(
            listener.addresses,
            vec!["192.0.2.1".parse::<std::net::IpAddr>().expect("an address")]
        );
        assert_eq!(rows.rows.len(), 1);
        assert_eq!(rows.rows[0].id, "1234abcd");
        assert_eq!(rows.rows[0].repository, "acme/web");
    }

    /// A program of the host is given no row of the workshop, whose sockets
    /// are in the container; the container's file, which has the workshop's
    /// rows alone, gives them all. A bad row of the workshop is refused in
    /// the machine's file too.
    #[test]
    fn a_program_of_the_host_is_given_no_row_of_the_workshop() {
        let file = |first: &str, second: &str| {
            format!(
                r#"{{"api": 1, "rows": [
                    {{"id": "deadbeef", "place": "{first}", "repository": "acme/api"}},
                    {{"id": "1234abcd", "place": "{second}", "repository": "acme/web"}}]}}"#
            )
        };
        let names = |text: &str| -> Vec<String> {
            let rows = read(text).expect("the file reads").rows;
            rows.into_iter().map(|row| row.repository).collect()
        };
        assert_eq!(names(&file("workshop", "host")), ["acme/web"]);
        assert_eq!(names(&file("host", "workshop")), ["acme/api"]);
        assert_eq!(
            names(&file("workshop", "workshop")),
            ["acme/api", "acme/web"]
        );
        let bad = file("workshop", "host").replace("acme/api", "api");
        assert!(read(&bad).is_err(), "a bad row is refused at any place");
    }

    /// A key the reader does not know is a refusal: the file comes whole
    /// from root or not at all.
    #[test]
    fn an_unknown_key_is_refused() {
        let e = read(r#"{"api": 1, "rows": [], "secrets": true}"#);
        assert!(e.is_err(), "unknown keys are refused");
        let e = read(
            r#"{"api": 1, "rows": [{"id": "1234abcd", "place": "host", "repository": "acme/web", "extra": 1}]}"#,
        );
        assert!(e.is_err(), "an unknown key in a row is refused");
    }

    /// A file of another version, and a row of another shape, are plain
    /// words: the caller exits 78 on them.
    #[test]
    fn a_malformed_file_answers_plain_words() {
        let e = read(r#"{"api": 2, "rows": []}"#).expect_err("api 2 is refused");
        assert!(e.contains("api 2"), "{e}");
        let e = read(r#"{"api": 1, "rows": [{"id": "ZZ34abcd", "place": "host", "repository": "acme/web"}]}"#)
            .expect_err("a bad id is refused");
        assert!(e.contains("hex digits"), "{e}");
        let e = read(r#"{"api": 1, "rows": [{"id": "1234abcd", "place": "elsewhere", "repository": "acme/web"}]}"#)
            .expect_err("a bad place is refused");
        assert!(e.contains("host nor workshop"), "{e}");
        let e = read(
            r#"{"api": 1, "rows": [{"id": "1234abcd", "place": "host", "repository": "web"}]}"#,
        )
        .expect_err("a bare name is refused");
        assert!(e.contains("owner/name"), "{e}");
        let e = read(
            r#"{"api": 1, "rows": [{"id": "1234abcd", "place": "host", "repository": "acme/web"},
                                    {"id": "1234abcd", "place": "host", "repository": "acme/api"}]}"#,
        )
        .expect_err("two rows with one id are refused");
        assert!(e.contains("repeats the id"), "{e}");
        let e = Rows::read(Path::new("/nonexistent/p0b/rows.json")).expect_err("no file");
        assert!(e.contains("does not read"), "{e}");
    }

    /// The id is eight lower case hex digits, and the repository an
    /// `owner/name` of plain words.
    #[test]
    fn the_words_the_reader_admits_are_narrow() {
        assert!(is_row_id("0123abcd"));
        assert!(!is_row_id("0123ABCD"));
        assert!(!is_row_id("1234abc"));
        assert!(!is_row_id(""));
        assert!(is_repository("acme/web"));
        assert!(is_repository("ac-me/web_v2.1"));
        assert!(!is_repository("web"));
        assert!(!is_repository("acme/web/extra"));
        assert!(!is_repository("/web"));
        assert!(!is_repository("acme/"));
        assert!(!is_repository("ac me/web"));
    }
}
