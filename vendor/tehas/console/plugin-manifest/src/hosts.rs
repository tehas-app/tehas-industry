//! The git hosts the release names for plugin distribution, as data
//! (tehas-app/tehas-factory#5087, DS8 3.2).
//!
//! `api/plugins-hosts` is compiled in beside the other api files: the
//! release's own reading of a remote, the owner and name of it, reads
//! the host list from this file alone, never from a constant and never
//! from text a plugin carries. The vetting of a vendor library and the
//! address one file of an upstream is read at ask this file too. A file
//! that does not parse names no host: no remote reads as a project.
//!
//! A row is one provider: its lower case domain and the address one
//! file of one commit there is fetched at. The address holds each of
//! the four words owner, repo, commit and file exactly once in braces
//! and nothing else in braces, its host is literal, and the substituted
//! parts keep their own checks (a plain file name, a 40 hexadecimal
//! commit, owner and name). The template is never filled from text of a
//! plugin's manifest: the parts come from the parsed upstream, which
//! was read from the manifest by the manifest module, or from the
//! caller's own values.

use serde::Deserialize;

/// One provider: its host, and the address of one file of one commit there.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitHost {
    /// The lower case domain name, as a remote and the entry name it.
    pub host: String,
    /// The address template, held to its shape by [`parse`].
    file: String,
}

/// The named git hosts of the release, `api/plugins-hosts`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hosts {
    /// The providers, one row each.
    git: Vec<GitHost>,
}

/// The file as it stands: the api and the rows, checked by [`parse`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostsFile {
    api: u8,
    git: Vec<GitHost>,
}

/// The four words a file template must hold, each exactly once.
const WORDS: [&str; 4] = ["owner", "repo", "commit", "file"];

/// Whether `h` is a lower case domain name: dot-separated labels of
/// lower case letters, digits and inner dashes, at least two labels, no
/// empty label, and the last label beginning with a letter: a label of
/// digits alone stands among the first ones, as `163.com` is a real
/// host the schema takes, while an address of numbers, and what a URL
/// parser reads as one such as `0x7f.0.0.1`, names no host. A trailing
/// dot and a name without a dot are no plain domain, of a row or of a
/// file (tehas-app/tehas-factory#5087).
pub fn is_domain(h: &str) -> bool {
    h.contains('.')
        && h.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
        && h[h.rfind('.').unwrap_or(0) + 1..]
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase())
}

/// Whether the template's host is literal: the authority of the
/// address, lower case, with no user, port, braces or any other sign.
fn is_literal_authority(a: &str) -> bool {
    !a.is_empty()
        && a.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

/// Whether the whole address of a row holds each of the four words
/// exactly once in braces and nothing else in braces, and carries no
/// user, port, query or fragment beyond what the shape allows.
fn words_and_shape(file: &str) -> Result<(), String> {
    let after = file
        .strip_prefix("https://")
        .ok_or_else(|| "the address does not begin https://".to_string())?;
    if after.contains('?') || after.contains('#') {
        return Err("the address carries a query or a fragment".to_string());
    }
    let authority = after.split('/').next().unwrap_or(after);
    if authority.contains('@') || authority.contains(':') {
        return Err("the address carries a user or a port".to_string());
    }
    if !after.contains('/') {
        return Err("the address holds no path".to_string());
    }
    if !is_literal_authority(authority) || !is_domain(authority) {
        return Err(format!(
            "the address of the file is not the plain domain of a host: {file}"
        ));
    }
    for part in after[authority.len() + 1..].split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!(
                "the address holds a path part that is empty, one dot or two: {file}"
            ));
        }
        if !part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".~_-{}/".contains(&b))
        {
            return Err(format!(
                "the address holds a character the schema does not let: {file}"
            ));
        }
    }
    let mut rest = file;
    let mut seen = [0u8; 4];
    while let Some(open) = rest.find('{') {
        if open == 0 || !rest[..open].bytes().all(|b| b != b'}') {
            return Err(format!("the address holds a brace out of a word: {file}"));
        }
        let close = rest
            .find('}')
            .ok_or_else(|| format!("the address holds an unclosed brace: {file}"))?;
        let word = &rest[open + 1..close];
        let Some(at) = WORDS.iter().position(|w| *w == word) else {
            return Err(format!(
                "the address holds the word {word}, which is none of the four: {file}"
            ));
        };
        seen[at] += 1;
        rest = &rest[close + 1..];
    }
    if rest.contains('}') {
        return Err(format!("the address holds a brace out of a word: {file}"));
    }
    for (at, word) in WORDS.iter().enumerate() {
        if seen[at] != 1 {
            return Err(format!(
                "the address holds the word {word} {} time(s), not once: {file}",
                seen[at]
            ));
        }
    }
    Ok(())
}

/// Read the file. A file that does not parse, or whose rows fail their
/// shape, is refused by name: the caller that compiles it in reads such
/// a file as naming no host.
pub fn parse(bytes: &[u8]) -> Result<Hosts, String> {
    if bytes.starts_with("\u{feff}".as_bytes()) {
        return Err("the hosts file begins with a byte order mark".to_string());
    }
    let file: HostsFile =
        serde_json::from_slice(bytes).map_err(|e| format!("the hosts file does not parse: {e}"))?;
    if file.api != 1 {
        return Err(format!("the hosts file's api is {}, not 1", file.api));
    }
    let mut named: Vec<&str> = Vec::new();
    for (n, row) in file.git.iter().enumerate() {
        if !is_domain(&row.host) {
            return Err(format!(
                "git {}: the host is no lower case domain name: {}",
                n + 1,
                row.host
            ));
        }
        if named.contains(&row.host.as_str()) {
            return Err(format!(
                "git {}: the host {} stands in two rows",
                n + 1,
                row.host
            ));
        }
        named.push(row.host.as_str());
        words_and_shape(&row.file).map_err(|e| format!("git {}, host {}: {e}", n + 1, row.host))?;
    }
    Ok(Hosts { git: file.git })
}

static SHIPPED: std::sync::OnceLock<Hosts> = std::sync::OnceLock::new();

/// The release's own file, compiled in; a file that does not parse
/// names no host (tehas-app/tehas-factory#5087).
pub fn shipped() -> &'static Hosts {
    SHIPPED.get_or_init(|| {
        const FILE: &[u8] = include_bytes!("../../../api/plugins-hosts");
        parse(FILE).unwrap_or(Hosts { git: Vec::new() })
    })
}

impl Hosts {
    /// The named hosts in the order of the file, for a refusal that
    /// prints the list it was given (the vetting refusal text of the
    /// dist module).
    pub fn listed(&self) -> Vec<&str> {
        self.git.iter().map(|g| g.host.as_str()).collect()
    }

    /// Whether the release names `host` as a git provider.
    pub fn names(&self, host: &str) -> bool {
        self.git.iter().any(|g| g.host == host)
    }

    /// The address one file of one commit of `owner`'s `repo` is read at,
    /// built from the row of the named host alone, or None for a host the
    /// file does not name. The parts keep their own checks (a plain file
    /// name, a 40 hexadecimal commit, owner and name), so an address
    /// leaves only for parts that could have stood in a row.
    pub fn file_url(
        &self,
        host: &str,
        owner: &str,
        repo: &str,
        commit: &str,
        file: &str,
    ) -> Option<String> {
        let row = self.git.iter().find(|g| g.host == host)?;
        let plain_file = !file.is_empty()
            && !file.starts_with('/')
            && file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
            && file.split('/').all(|p| !matches!(p, "" | "." | ".."));
        // A lone dot and a double dot are no owner and no name: refused
        // here, before the row is filled with them, though is_repo alone
        // lets them through (tehas-app/tehas-factory#5087).
        let parts_ok = !matches!(owner, "." | "..")
            && !matches!(repo, "." | "..")
            && crate::shapes::is_repo(&format!("{owner}/{repo}"))
            && commit.len() == 40
            && commit
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
        if !plain_file || !parts_ok {
            return None;
        }
        let filled = row
            .file
            .replace("{owner}", owner)
            .replace("{repo}", repo)
            .replace("{commit}", commit)
            .replace("{file}", file);
        Some(filled)
    }

    /// owner/name of a remote on one of the named hosts, as git writes
    /// its URL: the parser of the release's remote reading, moved here
    /// unchanged (tehas-app/tehas-factory#5087). None for another host,
    /// for an unnamed one, or for a path.
    pub fn project_of(&self, remote: &str) -> Option<String> {
        let url = remote.trim();
        let (authority, path) = match url.split_once("://") {
            Some((_, rest)) => rest.split_once('/')?,
            None => url.split_once(':')?,
        };
        let host = authority.rsplit('@').next()?;
        let host = host.split(':').next()?;
        if !self.git.iter().any(|g| g.host.eq_ignore_ascii_case(host)) {
            return None;
        }
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        crate::shapes::is_repo(path).then(|| path.to_string())
    }

    /// The address a project is cloned from, the other way of
    /// [`Hosts::project_of`]: on the host of the first row, the release's
    /// own. None for a file that names no host, and for a project that is no
    /// owner and name or would not be read back as the same one.
    pub fn address_of(&self, project: &str) -> Option<String> {
        let url = format!("https://{}/{project}", self.git.first()?.host);
        let dots = project.split('/').any(|part| matches!(part, "." | ".."));
        (!dots && self.project_of(&url).as_deref() == Some(project)).then_some(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{"api":1,"git":[{"host":"github.com","file":"https://raw.githubusercontent.com/{owner}/{repo}/{commit}/{file}"}]}"#;
    const TWO: &str = r#"{"api":1,"git":[{"host":"github.com","file":"https://raw.githubusercontent.com/{owner}/{repo}/{commit}/{file}"},{"host":"gitlab.com","file":"https://gitlab.com/{owner}/{repo}/-/raw/{commit}/{file}"}]}"#;

    fn hosts(json: &str) -> Hosts {
        parse(json.as_bytes()).unwrap_or_else(|e| panic!("the file must parse: {e}"))
    }
    fn refused(json: &str) -> String {
        parse(json.as_bytes()).expect_err("the file must be refused")
    }

    #[test]
    fn a_file_that_does_not_parse_names_no_host() {
        assert!(parse(b"").is_err());
        assert!(parse(b"{ not json").is_err());
        // The shipped path reads a refused file as naming no host.
        let none = parse(b"nonsense").unwrap_or(Hosts { git: Vec::new() });
        assert!(!none.names("github.com"));
        assert_eq!(
            none.file_url("github.com", "o", "r", &"a".repeat(40), "f.js"),
            None
        );
        assert_eq!(none.project_of("https://github.com/o/r.git"), None);
    }

    #[test]
    fn the_address_of_a_project_is_read_back_as_the_project_on_every_row() {
        for row in &shipped().git {
            let alone = Hosts {
                git: vec![row.clone()],
            };
            let url = alone.address_of("acme/widget_1.x").unwrap();
            assert_eq!(url, format!("https://{}/acme/widget_1.x", row.host));
            assert_eq!(alone.project_of(&url).as_deref(), Some("acme/widget_1.x"));
        }
        let two = hosts(TWO).address_of("o/r");
        assert_eq!(
            two.as_deref(),
            Some("https://github.com/o/r"),
            "the first row"
        );
        assert_eq!(Hosts { git: Vec::new() }.address_of("o/r"), None);
        for bad in [
            "", "o", "o/r/s", "../r", "o/..", "o/r;id", "o/ r", "o/r.git", "/o/r",
        ] {
            assert_eq!(hosts(GOOD).address_of(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_api_of_one_and_the_closed_rows_stand() {
        assert_eq!(
            refused(r#"{"api":2,"git":[]}"#),
            "the hosts file's api is 2, not 1"
        );
        assert!(refused(r#"{"api":1,"git":[],"more":false}"#).contains("more"));
        assert!(refused(r#"{"api":1,"git":[{"host":"github.com"}]}"#).contains("file"));
        assert!(refused(r#"{"api":1,"git":[{"host":"github.com","file":"https://x/{owner}/{repo}/{commit}/{file}","extra":1}]}"#).contains("extra"));
    }

    #[test]
    fn the_host_is_a_lower_case_domain_name() {
        for bad in [
            "",
            "GitHub.com",
            "git_hub.com",
            "-github.com",
            "github-.com",
            "github",
            "github..com",
            "github.c!m",
        ] {
            let json = format!(
                r#"{{"api":1,"git":[{{"host":"{bad}","file":"https://raw.example/{{owner}}/{{repo}}/{{commit}}/{{file}}"}}]}}"#
            );
            assert!(refused(&json).contains("no lower case domain"), "{bad}");
        }
    }

    #[test]
    fn no_host_of_a_row_or_of_a_file_is_an_address_of_numbers_or_a_trailing_dot_or_a_name_without_a_dot(
    ) {
        // The row's own host and the host of its file are plain lower
        // case domains alike (tehas-app/tehas-factory#5087).
        for bad_host in ["192.0.2.5", "github.com.", "github", "github.com.."] {
            let json = format!(
                r#"{{"api":1,"git":[{{"host":"{bad_host}","file":"https://raw.example/{{owner}}/{{repo}}/{{commit}}/{{file}}"}}]}}"#
            );
            assert!(
                parse(json.as_bytes()).is_err(),
                "the row host must be refused: {bad_host}"
            );
        }
        for bad_authority in ["192.0.2.5", "raw.github.com.", "raw", "raw..github.com"] {
            let json = format!(
                r#"{{"api":1,"git":[{{"host":"github.com","file":"https://{bad_authority}/{{owner}}/{{repo}}/{{commit}}/{{file}}"}}]}}"#
            );
            assert!(
                parse(json.as_bytes()).is_err(),
                "the file host must be refused: {bad_authority}"
            );
        }
        // The shipped shapes still stand: a row of one domain and a
        // file of another domain, each a plain domain of letters.
        assert!(parse(GOOD.as_bytes()).is_ok());
    }

    #[test]
    fn the_path_holds_no_empty_dot_or_double_dot_part_and_only_the_let_characters() {
        for bad in [
            "https://raw.example//{owner}/{repo}/{commit}/{file}",
            "https://raw.example/{owner}/./{repo}/{commit}/{file}",
            "https://raw.example/{owner}/../{repo}/{commit}/{file}",
            "https://raw.example/{owner}/{repo}/{commit}/{file}%7b",
            "https://raw.example/{owner}/{repo}/{commit}/{file} ",
        ] {
            let json = format!(r#"{{"api":1,"git":[{{"host":"github.com","file":"{bad}"}}]}}"#);
            assert!(
                parse(json.as_bytes()).is_err(),
                "the path must be refused: {bad}"
            );
        }
        // The schema and the reader hold the same characters now, and a
        // label of digits alone stands when the host holds a letter:
        // 163.com is a real host the schema takes.
        assert!(parse(
            r#"{"api":1,"git":[{"host":"163.com","file":"https://raw.example/{owner}/{repo}/{commit}/{file}"}]}"#
                .as_bytes()
        )
        .is_ok());
    }

    #[test]
    fn the_last_label_of_a_row_and_of_a_file_host_begins_with_a_letter() {
        // An address of numbers names no host, and neither does what a
        // URL parser reads as one: the last label begins with a letter,
        // of the row and of the file alike, while a label of digits
        // alone still stands among the first ones, as 163.com is a real
        // host on the network (tehas-app/tehas-factory#5087).
        for bad_host in ["127.0.0.1", "0x7f.0.0.1", "github.0x7f", "github.1"] {
            let json = format!(
                r#"{{"api":1,"git":[{{"host":"{bad_host}","file":"https://raw.example/{{owner}}/{{repo}}/{{commit}}/{{file}}"}}]}}"#
            );
            assert!(
                parse(json.as_bytes()).is_err(),
                "the row host must be refused: {bad_host}"
            );
        }
        for bad_authority in ["127.0.0.1", "0x7f.0.0.1", "raw.github.0x7f"] {
            let json = format!(
                r#"{{"api":1,"git":[{{"host":"github.com","file":"https://{bad_authority}/{{owner}}/{{repo}}/{{commit}}/{{file}}"}}]}}"#
            );
            assert!(
                parse(json.as_bytes()).is_err(),
                "the file host must be refused: {bad_authority}"
            );
        }
        // The shapes the rule keeps: digits among the first labels, a
        // letter beginning the last, of the row and of the file.
        assert!(parse(
            r#"{"api":1,"git":[{"host":"163.com","file":"https://163.com/{owner}/{repo}/{commit}/{file}"}]}"#
                .as_bytes()
        )
        .is_ok());
    }

    #[test]
    fn a_second_row_of_one_host_is_refused() {
        let json = r#"{"api":1,"git":[{"host":"github.com","file":"https://a.example/{owner}/{repo}/{commit}/{file}"},{"host":"github.com","file":"https://b.example/{owner}/{repo}/{commit}/{file}"}]}"#;
        assert!(refused(json).contains("stands in two rows"));
    }

    #[test]
    fn the_file_address_is_https_without_user_port_query_or_fragment() {
        for bad in [
            "http://raw.example/{owner}/{repo}/{commit}/{file}",
            "https://user@raw.example/{owner}/{repo}/{commit}/{file}",
            "https://raw.example:8443/{owner}/{repo}/{commit}/{file}",
            "https://raw.example/{owner}/{repo}/{commit}/{file}?x=1",
            "https://raw.example/{owner}/{repo}/{commit}/{file}#x",
            "https://RAWW.example/{owner}/{repo}/{commit}/{file}",
            "https://raw.example",
        ] {
            let json = format!(r#"{{"api":1,"git":[{{"host":"github.com","file":"{bad}"}}]}}"#,);
            assert!(
                parse(json.as_bytes()).is_err(),
                "the address must be refused: {bad}"
            );
        }
    }

    #[test]
    fn the_file_holds_the_four_words_each_once_and_nothing_else_in_braces() {
        let base = "https://raw.example/";
        for bad in [
            format!("{base}{{owner}}/{{repo}}/{{commit}}"),
            format!("{base}{{owner}}/{{repo}}/{{commit}}/{{file}}/{{file}}"),
            format!("{base}{{owner}}/{{repo}}/{{commit}}/{{file}}/{{branch}}"),
            format!("{base}{{owner}}/{{repo}}/{{commit}}/{{file}}{base}extra}}"),
            format!("{base}{{owner}}/{{repo}}/{{commit}}/{{file"),
            format!("{base}owner/repo/commit/file"),
        ] {
            let json = format!(r#"{{"api":1,"git":[{{"host":"github.com","file":"{bad}"}}]}}"#);
            assert!(parse(json.as_bytes()).is_err(), "must be refused: {bad}");
        }
    }

    #[test]
    fn the_named_host_answers_and_another_does_not() {
        let h = hosts(GOOD);
        assert!(h.names("github.com"));
        assert!(!h.names("gitlab.com"));
        assert!(!h.names("GitHub.com"));
        assert!(!h.names("github.com.evil"));
    }

    #[test]
    fn the_row_of_the_named_host_answers_the_address() {
        let h = hosts(GOOD);
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            h.file_url("github.com", "tehas-app", "tehas-factory", commit, "lib/pad.js").as_deref(),
            Some("https://raw.githubusercontent.com/tehas-app/tehas-factory/0123456789abcdef0123456789abcdef01234567/lib/pad.js")
        );
    }

    #[test]
    fn a_second_row_is_one_more_provider() {
        let h = hosts(TWO);
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert!(h.names("gitlab.com"));
        assert_eq!(
            h.file_url("gitlab.com", "o", "r", commit, "x.js")
                .as_deref(),
            Some("https://gitlab.com/o/r/-/raw/0123456789abcdef0123456789abcdef01234567/x.js")
        );
    }

    #[test]
    fn an_unnamed_host_has_no_address() {
        let h = hosts(GOOD);
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(h.file_url("gitlab.com", "o", "r", commit, "x.js"), None);
    }

    #[test]
    fn the_parts_are_checked_before_the_fill() {
        let h = hosts(GOOD);
        let commit = "0123456789abcdef0123456789abcdef01234567";
        // The plain file name, the 40 hexadecimal commit, owner and name.
        assert_eq!(h.file_url("github.com", "o", "r", commit, ""), None);
        assert_eq!(h.file_url("github.com", "o", "r", commit, "/x.js"), None);
        assert_eq!(h.file_url("github.com", "o", "r", commit, "../x.js"), None);
        assert_eq!(
            h.file_url("github.com", "o", "r", commit, "a/../x.js"),
            None
        );
        assert_eq!(h.file_url("github.com", "o", "r", commit, "x?y.js"), None);
        assert_eq!(h.file_url("github.com", "o", "r", "deadbeef", "x.js"), None);
        assert_eq!(
            h.file_url("github.com", "o", "r", &commit.to_uppercase(), "x.js"),
            None
        );
        assert_eq!(
            h.file_url("github.com", "owner/name", "r", commit, "x.js"),
            None
        );
        assert_eq!(h.file_url("github.com", "o", "", commit, "x.js"), None);
    }

    #[test]
    fn a_dot_or_a_double_dot_as_owner_or_name_is_refused_before_the_fill() {
        let h = hosts(GOOD);
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(h.file_url("github.com", ".", "r", commit, "x.js"), None);
        assert_eq!(h.file_url("github.com", "..", "r", commit, "x.js"), None);
        assert_eq!(h.file_url("github.com", "o", ".", commit, "x.js"), None);
        assert_eq!(h.file_url("github.com", "o", "..", commit, "x.js"), None);
    }

    #[test]
    fn a_remote_of_a_named_host_gives_owner_and_name() {
        let h = hosts(GOOD);
        for (url, repo) in [
            ("https://github.com/o/n.git", "o/n"),
            ("https://github.com/o/n", "o/n"),
            ("https://github.com/o/n/", "o/n"),
            ("https://x-access-token:t@GitHub.com/o/n.git", "o/n"),
            ("http://github.com/o/n.git", "o/n"),
            ("git@github.com:o/n.git", "o/n"),
            ("git@github.com:/o/n.git", "o/n"),
            ("github.com:o/n", "o/n"),
            ("ssh://git@github.com/o/n.git", "o/n"),
            ("ssh://git@github.com:22/o/n", "o/n"),
            ("git://github.com/o/n.git\n", "o/n"),
        ] {
            assert_eq!(h.project_of(url).as_deref(), Some(repo), "{url}");
        }
    }

    #[test]
    fn a_remote_of_an_unnamed_host_or_a_stranger_is_none() {
        let h = hosts(GOOD);
        for url in [
            "",
            "/srv/git/o/n.git",
            "../origin",
            "file:///srv/o/n.git",
            "https://gitlab.com/o/n.git",
            "https://github.com.evil/o/n.git",
            "git@example.org:o/n.git",
            "https://github.com/o/n/x",
            "https://github.com/o",
        ] {
            assert_eq!(h.project_of(url), None, "{url}");
        }
        let two = hosts(TWO);
        assert_eq!(
            two.project_of("https://gitlab.com/o/n.git").as_deref(),
            Some("o/n")
        );
    }

    #[test]
    fn the_shipped_file_names_github_and_answers_the_raw_address() {
        let h = shipped();
        assert!(h.names("github.com"));
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            h.file_url("github.com", "tehas-app", "tehas-factory", commit, "a.js").as_deref(),
            Some("https://raw.githubusercontent.com/tehas-app/tehas-factory/0123456789abcdef0123456789abcdef01234567/a.js")
        );
        assert_eq!(
            h.project_of("https://github.com/tehas-app/tehas-factory.git")
                .as_deref(),
            Some("tehas-app/tehas-factory")
        );
    }
}
