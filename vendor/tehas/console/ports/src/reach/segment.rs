//! One path segment: how a value is written into it, and the one place
//! where its slash may stand. A path that holds an escaped slash fits a
//! label row and nothing else (tehas-app/tehas-factory#5752).

use super::{label_ok, percent, root_fills, segments, Asked, Class, Reach};

/// `value` percent-encoded as one segment, every byte but the unreserved
/// ones of RFC 3986; None where it is empty, `.` or `..`, or holds a `/`,
/// a `%`, a control character or NUL.
pub fn segment_of(value: &str) -> Option<String> {
    let refused = value.is_empty()
        || value == "."
        || value == ".."
        || value.contains(['/', '%'])
        || value.chars().any(char::is_control);
    if refused {
        return None;
    }
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

/// `value` percent-encoded as one segment for the label kind: the slash
/// of a mark's name speaks its percent form inside the one segment and
/// the space its, the dot stands; every other byte as `segment_of`
/// speaks it. A value with an empty part, or a part that is a dot or two
/// dots (a leading or trailing slash is an empty part), is None.
pub fn label_segment(value: &str) -> Option<String> {
    Some(
        value
            .split('/')
            .map(segment_of)
            .collect::<Option<Vec<String>>>()?
            .join("%2F"),
    )
}

/// Whether the raw path holds an escaped slash, in either case.
pub(super) fn escapes_a_slash(path: &str) -> bool {
    path.contains("%2F") || path.contains("%2f")
}

/// Whether a template's segment is a variable in braces.
fn is_variable(segment: &str) -> bool {
    segment.len() > 2 && segment.starts_with('{') && segment.ends_with('}')
}

impl Reach {
    /// Whether `asked` is a label row of the reach on the repository
    /// `repo`, its last segment a mark's name in the one spelling
    /// [`label_segment`] writes. A label row is a chosen row under a root
    /// that carries no figure and ends in a variable; the vet holds that
    /// variable to the label kind. Its `DELETE` and the `GET` of its path
    /// are taken, with no query, and no other segment holds an escape.
    ///
    /// The name is decoded once and written again, and the bytes must be
    /// those that came: so it holds no percent, no empty part and no dot
    /// part, and a path decoded again further on stays under the row's
    /// own words.
    pub(super) fn is_label_row(&self, repo: &str, class: Class, asked: &Asked<'_>) -> bool {
        if !matches!(class, Class::Factory | Class::Person) || asked.query.is_some() {
            return false;
        }
        let given: Vec<&str> = asked.path.split('/').collect();
        let Some((name, lead)) = given.split_last() else {
            return false;
        };
        let plain = |s: &&str| !s.is_empty() && *s != "." && *s != ".." && !s.contains('%');
        let named = percent(name)
            .is_some_and(|v| label_ok(&v) && label_segment(&v).as_deref() == Some(*name));
        if !named || lead.first() != Some(&"") || !lead[1..].iter().all(plain) {
            return false;
        }
        self.chosen.iter().any(|row| {
            let template: Vec<&str> = row.path.split('/').collect();
            row.carried.is_none()
                && (asked.method == "GET" || asked.method == "DELETE" && row.method == "DELETE")
                && template.len() == given.len()
                && template.last().is_some_and(|t| is_variable(t))
                && template
                    .iter()
                    .zip(lead)
                    .all(|(t, g)| is_variable(t) || t == g)
                && self.roots.iter().any(|root| {
                    let (of_root, of_row) = (segments(&root.path), segments(&row.path));
                    root.origin == asked.origin
                        && of_row.len() > of_root.len()
                        && of_row.starts_with(&of_root)
                        && root_fills(root, asked.path, repo)
                })
        })
    }
}

/// The laws of the escaped slash, on the fixture words of the reach laws.
#[cfg(test)]
mod laws {
    use super::escapes_a_slash;
    use crate::reach::laws::reach;
    use crate::reach::{percent, Asked, Carrier, Chosen, Class, Fit, Reach};

    const REPO: &str = "acme/widgets";

    /// The fixture reach with the two label rows, a mark taken off an item
    /// and a mark of the shed, and a chosen row that carries its figure.
    fn labelled() -> Reach {
        let mut r = reach();
        let shed = "/v9/yards/{owner}/sheds/{name}";
        for (method, past, carried) in [
            ("DELETE", "items/{no}/marks/{mark}", None),
            ("PATCH", "marks/{mark}", None),
            (
                "DELETE",
                "items/{no}/waits/{wait}",
                Some(Carrier {
                    variable: "wait".to_string(),
                    read: "items.get".to_string(),
                    field: "id".to_string(),
                    read_arg: "number".to_string(),
                    write_arg: "no".to_string(),
                }),
            ),
        ] {
            r.chosen.push(Chosen {
                method: method.to_string(),
                path: format!("{shed}/{past}"),
                carried,
            });
        }
        r.check().expect("the label rows keep every law");
        r
    }

    const SHED: &str = "/v9/yards/acme/sheds/widgets";

    fn asks<'a>(method: &'a str, path: &'a str) -> Asked<'a> {
        Asked {
            origin: "depot",
            method,
            path,
            query: None,
        }
    }

    #[test]
    fn a_label_row_takes_a_name_with_an_escaped_slash() {
        let r = labelled();
        for name in ["kind%2Fbug", "a%2Fb%2Fc", "my%20kind%2Fv2.2", "a%3Ab%2Fc_d"] {
            for class in [Class::Factory, Class::Person] {
                for (method, past) in [
                    ("DELETE", "items/7/marks"),
                    ("GET", "items/7/marks"),
                    ("GET", "marks"),
                ] {
                    let path = format!("{SHED}/{past}/{name}");
                    assert_eq!(
                        r.filled(REPO, class, &asks(method, &path)),
                        vec![Fit::Root],
                        "{method} {path}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_path_with_an_escaped_slash_fits_only_a_label_row() {
        let r = labelled();
        let item = format!("{SHED}/items/7/marks");
        // One spelling of a name, whole and inside the label's own rules.
        let long = format!("{}%2Fb", "l".repeat(49));
        for name in [
            "kind%2fbug",
            "%6Bind%2Fbug",
            "kind%2Fbug%20",
            "kind%252Fbug",
            "kind%2F%252E",
            "%2Fx",
            "x%2F",
            "%2F",
            "a%2F%2Fb",
            "a%2F.%2Fb",
            "a%2F..%2Fb",
            "a%2F%2E%2E%2Fb",
            "..%2Fb",
            "a%2F..",
            "a%5Cb%2Fc",
            "a%2Fb%5C",
            "a%2Fb%3Bc",
            "a%2Fb;c",
            "a%2Fb%00",
            "a%2Fb%0A",
            "a%2Fb%3Fc",
            "a%2Fb%23c",
            "a%2Fb%26c",
            "a%2Fb%C3%A9",
            "a%2Fb%zz",
            "a%2Fb%2",
            "a:b%2Fc",
            "a%2Fb/",
            "a%2Fb/c",
            "a/b%2Fc",
            "/a%2Fb",
            long.as_str(),
        ] {
            // The space at the end is a name's own byte and stands.
            let stands = name == "kind%2Fbug%20";
            let path = format!("{item}/{name}");
            assert_eq!(
                r.filled(REPO, Class::Factory, &asks("DELETE", &path)),
                if stands { vec![Fit::Root] } else { vec![] },
                "{path}"
            );
        }
        // No other segment, route, repository or method.
        for (method, path) in [
            ("PATCH", format!("{SHED}/marks/a%2Fb")),
            ("DELETE", format!("{SHED}/marks/a%2Fb")),
            ("POST", format!("{item}/a%2Fb")),
            ("PUT", format!("{item}/a%2Fb")),
            ("PATCH", format!("{item}/a%2Fb")),
            ("HEAD", format!("{item}/a%2Fb")),
            ("DELETE", format!("{SHED}/items/7%2F8/marks/a")),
            ("DELETE", format!("{SHED}/items/7%2F8/marks/a%2Fb")),
            ("DELETE", format!("{SHED}/items/%37/marks/a%2Fb")),
            ("DELETE", format!("{SHED}/items/../marks/a%2Fb")),
            ("DELETE", format!("{SHED}/items//marks/a%2Fb")),
            ("DELETE", format!("{SHED}/items/7/marks%2Fa")),
            ("DELETE", format!("{SHED}/items/7/%6Darks/a%2Fb")),
            ("DELETE", format!("{SHED}/items/7/waits/1%2F2")),
            ("GET", format!("{SHED}/items/7/waits/1%2F2")),
            ("GET", format!("{SHED}/items/7/notes/a%2Fb")),
            ("GET", format!("{SHED}/files/a%2Fb")),
            ("GET", format!("{SHED}%2Fmarks")),
            ("GET", format!("{SHED}%2Fmarks%2Fa")),
            (
                "DELETE",
                "/v9/yards/beta/sheds/widgets/items/7/marks/a%2Fb".to_string(),
            ),
            (
                "DELETE",
                "/v9/yards/acme/sheds/others/items/7/marks/a%2Fb".to_string(),
            ),
            (
                "DELETE",
                "/v9/yards/acme%2Fx/sheds/widgets/items/7/marks/a".to_string(),
            ),
            (
                "DELETE",
                "/v9/yards/acme/sheds%2Fwidgets/items/7/marks/a%2Fb".to_string(),
            ),
            ("GET", "/v9%2Fask".to_string()),
            ("GET", "/v9%2fask".to_string()),
            ("GET", "/v9%2fseek".to_string()),
            ("DELETE", format!("{SHED}/items/7/MARKS/a%2Fb")),
            ("DELETE", format!("{SHED}/ITEMS/7/marks/a%2Fb")),
            ("GET", format!("{SHED}/MARKS/a%2Fb")),
            ("POST", "/v9%2Fcomment".to_string()),
            ("GET", "v9/yards/acme/sheds/widgets/marks/a%2Fb".to_string()),
        ] {
            for class in [
                Class::Factory,
                Class::Person,
                Class::None,
                Class::App,
                Class::Taken,
            ] {
                assert_eq!(
                    r.filled(REPO, class, &asks(method, &path)),
                    vec![],
                    "{method} {path}"
                );
            }
        }
        // Nor with a query, at another origin or for a class with no root.
        let path = format!("{item}/a%2Fb");
        for query in ["", "x=1", "per_page=1"] {
            let asked = Asked {
                query: Some(query),
                ..asks("DELETE", &path)
            };
            assert_eq!(r.filled(REPO, Class::Factory, &asked), vec![], "?{query}");
        }
        let elsewhere = Asked {
            origin: "annex",
            ..asks("DELETE", &path)
        };
        assert_eq!(r.filled(REPO, Class::Factory, &elsewhere), vec![]);
        for class in [Class::None, Class::App, Class::Taken] {
            assert_eq!(r.filled(REPO, class, &asks("DELETE", &path)), vec![]);
        }
        // A reach with no label row takes it nowhere.
        assert_eq!(
            reach().filled(REPO, Class::Factory, &asks("DELETE", &path)),
            vec![]
        );
    }

    #[test]
    fn a_name_with_an_escaped_slash_stays_under_its_row_however_often_it_is_decoded() {
        let r = labelled();
        let under = format!("{SHED}/items/7/marks/");
        let parts = [
            "a", ".", "..", "/", "%", "2", "F", "f", "%2F", "%2f", "%2E", "%25", "%5C", "%20", " ",
        ];
        let mut names = vec![String::new()];
        let mut taken = 0;
        for _ in 0..4 {
            names = names
                .iter()
                .flat_map(|n| parts.iter().map(move |p| format!("{n}{p}")))
                .collect();
            for name in names.iter().filter(|n| escapes_a_slash(n)) {
                let path = format!("{under}{name}");
                if r.filled(REPO, Class::Factory, &asks("DELETE", &path))
                    .is_empty()
                {
                    continue;
                }
                taken += 1;
                let mut read = path.clone();
                for _ in 0..3 {
                    read = percent(&read).expect("a taken name decodes");
                    let whole = |s: &str| !matches!(s, "" | "." | "..");
                    assert!(
                        read[1..].split('/').all(whole),
                        "{path} holds a dot or an empty part"
                    );
                    assert!(read.starts_with(&under), "{path} reads as {read}");
                }
            }
        }
        assert!(taken > 100, "the law met names with a slash: {taken}");
    }
}
