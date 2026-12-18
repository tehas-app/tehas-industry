//! Whether an Obeya release fits this industry, read from the release's
//! signed declaration, `tehas-obeya-<tag>-requires.json`
//! (docs/specs/2026-12-01-ui-layer.md, section 11.4). Pure: bytes and the
//! served table in, every problem out at once.
//!
//! The declaration is `{"requires":1,"apis":{...},"serves":{...}}`, each
//! map an API's name to its `major.minor`, all three keys always there. For
//! each API the release needs, one this industry does not serve, another
//! major, or an industry minor below the need is a misfit. For each API the
//! release serves for industry to read, one industry does not read, another
//! major, or a minor above the one industry reads is a misfit. An API
//! industry serves and the release does not name is fine. A name two
//! entries of one map share is a misfit too, refused rather than read with
//! the last value winning. A declaration that does not read, or whose
//! `requires` is not 1, does not fit: fail closed.
//! A version is two whole numbers joined by one dot, digits only, with no
//! leading zero, on both sides, as Obeya reads it.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

/// The one shape of the declaration this industry reads.
const REQUIRES: u32 = 1;

/// An API's version, `major.minor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Version {
    major: u32,
    minor: u32,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// `s` as a version: digits only on each side of one dot, no sign, space or
/// leading zero, so the value written back is the one read.
fn version(s: &str) -> Option<Version> {
    let number = |part: &str| {
        let plain = !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'));
        plain.then(|| part.parse::<u32>().ok()).flatten()
    };
    let (major, minor) = s.split_once('.')?;
    Some(Version {
        major: number(major)?,
        minor: number(minor)?,
    })
}

/// The declaration as it is written. Each map is read as the pairs it holds,
/// in order, so a name the file gives twice is seen and refused rather than
/// read with the last value winning (#2499).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    requires: u32,
    #[serde(deserialize_with = "pairs")]
    apis: Vec<(String, String)>,
    #[serde(deserialize_with = "pairs")]
    serves: Vec<(String, String)>,
}

/// A map of the declaration, read as its pairs: a name given twice is kept
/// twice, which a map would read with the last value alone.
fn pairs<'de, D>(deserializer: D) -> Result<Vec<(String, String)>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Pairs;
    impl<'de> serde::de::Visitor<'de> for Pairs {
        type Value = Vec<(String, String)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map of API names to major.minor versions")
        }
        // The concrete return type, not `Self::Value`: the architecture test
        // counts a `Value` word in a signature, and this reader holds no
        // JSON Value.
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Vec<(String, String)>, A::Error> {
            let mut out = Vec::new();
            while let Some((api, v)) = map.next_entry::<String, String>()? {
                out.push((api, v));
            }
            Ok(out)
        }
    }
    deserializer.deserialize_map(Pairs)
}

/// Every problem of the declaration `requires` against `served`, this
/// industry's table of `(api, "major.minor")`, each a sentence that names
/// the API and both versions; none when the release fits.
pub(super) fn fits(requires: &[u8], served: &[(&str, &str)]) -> Result<(), Vec<String>> {
    let declared: Declaration = serde_json::from_slice(requires)
        .map_err(|e| vec![format!("its declaration does not read: {e}")])?;
    if declared.requires != REQUIRES {
        return Err(vec![format!(
            "its declaration is \"requires\" {}, and this industry reads {REQUIRES}",
            declared.requires
        )]);
    }
    let mut problems = Vec::new();
    let mut table = BTreeMap::new();
    for (api, v) in served {
        match version(v) {
            Some(v) => {
                table.insert(*api, v);
            }
            None => problems.push(format!(
                "this industry serves {api} at {v:?}, which is not major.minor"
            )),
        }
    }
    for (side, entries) in [
        (Side::Needs, &declared.apis),
        (Side::Serves, &declared.serves),
    ] {
        // By name, so the problems come out in one order however the file
        // is written, and a name the file holds twice stands out.
        let mut by_name: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (api, v) in entries {
            by_name.entry(api.as_str()).or_default().push(v.as_str());
        }
        for (api, versions) in by_name {
            if versions.len() > 1 {
                problems.push(format!("its declaration names {api} twice"));
                continue;
            }
            let v = versions[0];
            let Some(theirs) = version(v) else {
                problems.push(format!(
                    "its declaration names {api} at {v:?}, which is not major.minor"
                ));
                continue;
            };
            let ours = table.get(api).copied();
            if let Some(problem) = side.misfit(api, theirs, ours) {
                problems.push(problem);
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Which map of the declaration an API is in.
#[derive(Clone, Copy)]
enum Side {
    /// `apis`: the release calls it, industry serves it.
    Needs,
    /// `serves`: the release serves it, industry reads it.
    Serves,
}

impl Side {
    /// The misfit of `api` at `theirs` against industry's `ours`, if any.
    fn misfit(self, api: &str, theirs: Version, ours: Option<Version>) -> Option<String> {
        match (self, ours) {
            (Side::Needs, None) => Some(format!(
                "it needs {api} {theirs}, and this industry does not serve {api}"
            )),
            (Side::Serves, None) => Some(format!(
                "it serves {api} {theirs}, and this industry does not read {api}"
            )),
            (Side::Needs, Some(ours))
                if ours.major != theirs.major || ours.minor < theirs.minor =>
            {
                Some(format!(
                    "it needs {api} {theirs}, and this industry serves {api} {ours}"
                ))
            }
            (Side::Serves, Some(ours))
                if ours.major != theirs.major || ours.minor < theirs.minor =>
            {
                Some(format!(
                    "it serves {api} {theirs}, and this industry reads {api} {ours}"
                ))
            }
            (_, Some(_)) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fits;

    /// The `obeya` API, which carries its annex's name, as the annex module
    /// writes it.
    const OBEYA: &str = settings::view::annex::NAME;

    /// The table industry v2.1.0 served, `api/versions.toml` at that tag.
    const SERVED: &[(&str, &str)] = &[
        (OBEYA, "2.0"),
        ("view-list", "2.0"),
        ("a2ui", "2.0"),
        ("gateway", "2.0"),
    ];

    fn declaring(apis: &str, serves: &str) -> Vec<u8> {
        format!("{{\"requires\":1,\"apis\":{{{apis}}},\"serves\":{{{serves}}}}}\n").into_bytes()
    }

    /// Obeya v2.0.0-alpha.4's own declaration, byte for byte.
    #[test]
    fn obeyas_first_declaration_fits() {
        let alpha4 =
            b"{\"requires\":1,\"apis\":{\"gateway\":\"2.0\",\"obeya\":\"2.0\"},\"serves\":{}}\n";
        assert_eq!(fits(alpha4, SERVED), Ok(()));
    }

    /// Obeya v2.0.0-beta.1's own declaration, byte for byte, as its release
    /// writes `tehas-obeya-v2.0.0-beta.1-requires.json`: the same 66 bytes as
    /// v2.0.0-alpha.4's, the trailing newline included.
    #[test]
    fn obeyas_beta1_declaration_fits() {
        let beta1 =
            b"{\"requires\":1,\"apis\":{\"gateway\":\"2.0\",\"obeya\":\"2.0\"},\"serves\":{}}\n";
        assert_eq!(fits(beta1, SERVED), Ok(()));
    }

    #[test]
    fn an_equal_version_fits_and_an_api_it_does_not_name_is_fine() {
        assert_eq!(fits(&declaring("\"obeya\":\"2.0\"", ""), SERVED), Ok(()));
        assert_eq!(fits(&declaring("", ""), SERVED), Ok(()));
    }

    #[test]
    fn an_older_minor_than_industry_serves_fits() {
        let served = &[(OBEYA, "2.3"), ("view-list", "2.3")];
        assert_eq!(
            fits(
                &declaring("\"obeya\":\"2.1\"", "\"view-list\":\"2.2\""),
                served
            ),
            Ok(())
        );
    }

    #[test]
    fn a_newer_minor_than_industry_serves_is_refused() {
        assert_eq!(
            fits(&declaring("\"obeya\":\"2.1\"", ""), SERVED),
            Err(vec![
                "it needs obeya 2.1, and this industry serves obeya 2.0".to_owned()
            ])
        );
    }

    #[test]
    fn another_major_is_refused_above_or_below() {
        for (need, served) in [("3.0", "2.0"), ("1.9", "2.0")] {
            assert_eq!(
                fits(
                    &declaring(&format!("\"gateway\":\"{need}\""), ""),
                    &[("gateway", served)]
                ),
                Err(vec![format!(
                    "it needs gateway {need}, and this industry serves gateway {served}"
                )])
            );
        }
    }

    #[test]
    fn an_api_industry_does_not_serve_is_refused() {
        assert_eq!(
            fits(&declaring("\"ledger\":\"1.0\"", ""), SERVED),
            Err(vec![
                "it needs ledger 1.0, and this industry does not serve ledger".to_owned()
            ])
        );
    }

    /// The view list goes the other way: industry reads it, so a release
    /// that serves a later minor than industry reads is refused, an older
    /// one fits, and one industry does not read is refused.
    #[test]
    fn what_the_release_serves_is_read_by_industry_at_its_version() {
        assert_eq!(
            fits(&declaring("", "\"view-list\":\"2.0\""), SERVED),
            Ok(())
        );
        assert_eq!(
            fits(&declaring("", "\"view-list\":\"2.1\""), SERVED),
            Err(vec![
                "it serves view-list 2.1, and this industry reads view-list 2.0".to_owned()
            ])
        );
        assert_eq!(
            fits(&declaring("", "\"view-list\":\"3.0\""), SERVED),
            Err(vec![
                "it serves view-list 3.0, and this industry reads view-list 2.0".to_owned()
            ])
        );
        assert_eq!(
            fits(&declaring("", "\"board\":\"1.0\""), SERVED),
            Err(vec![
                "it serves board 1.0, and this industry does not read board".to_owned()
            ])
        );
    }

    #[test]
    fn a_leading_zero_is_refused_in_the_declaration() {
        for bad in ["02.0", "2.00", "2.01", "00.0"] {
            assert_eq!(
                fits(&declaring(&format!("\"obeya\":\"{bad}\""), ""), SERVED),
                Err(vec![format!(
                    "its declaration names obeya at {bad:?}, which is not major.minor"
                )]),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_leading_zero_is_refused_in_what_industry_serves() {
        for bad in ["02.0", "2.00"] {
            assert_eq!(
                fits(&declaring("", ""), &[(OBEYA, bad)]),
                Err(vec![format!(
                    "this industry serves obeya at {bad:?}, which is not major.minor"
                )]),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_version_that_is_not_two_whole_numbers_is_refused() {
        for bad in ["2", "2.0.0", "+2.0", " 2.0", "2.0 ", "v2.0", "2.", ".0", ""] {
            assert!(
                fits(&declaring(&format!("\"obeya\":\"{bad}\""), ""), SERVED).is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn every_misfit_is_said_at_once() {
        let got = fits(
            &declaring(
                "\"gateway\":\"3.0\",\"obeya\":\"2.1\"",
                "\"view-list\":\"2.4\"",
            ),
            SERVED,
        );
        assert_eq!(
            got,
            Err(vec![
                "it needs gateway 3.0, and this industry serves gateway 2.0".to_owned(),
                "it needs obeya 2.1, and this industry serves obeya 2.0".to_owned(),
                "it serves view-list 2.4, and this industry reads view-list 2.0".to_owned(),
            ])
        );
    }

    /// A declaration that names one API twice in a map is refused, not read
    /// with the last value winning: a signed file of Obeya's own making
    /// holds no repeat, and reading one as it comes is not failing closed
    /// (#2499).
    #[test]
    fn a_declaration_that_names_an_api_twice_is_refused() {
        assert_eq!(
            fits(
                &declaring("\"obeya\":\"2.0\",\"obeya\":\"2.1\"", ""),
                SERVED
            ),
            Err(vec!["its declaration names obeya twice".to_owned()])
        );
        assert_eq!(
            fits(
                &declaring("", "\"view-list\":\"2.0\",\"view-list\":\"2.0\""),
                SERVED
            ),
            Err(vec!["its declaration names view-list twice".to_owned()])
        );
        // Named on both sides is not named twice in a map: the release may
        // need an API and serve one of that name's own.
        assert_eq!(
            fits(&declaring("\"obeya\":\"2.0\"", "\"obeya\":\"2.0\""), SERVED),
            Ok(())
        );
    }

    /// Fail closed: a declaration of another shape, one that is not JSON, one
    /// with a key missing or a key it does not know, or a version that is
    /// not a string, does not fit.
    #[test]
    fn a_declaration_that_does_not_read_does_not_fit() {
        let two = b"{\"requires\":2,\"apis\":{},\"serves\":{}}";
        assert_eq!(
            fits(two, SERVED),
            Err(vec![
                "its declaration is \"requires\" 2, and this industry reads 1".to_owned()
            ])
        );
        for bad in [
            &b""[..],
            b"not json",
            b"{\"apis\":{},\"serves\":{}}",
            b"{\"requires\":1,\"serves\":{}}",
            b"{\"requires\":1,\"apis\":{}}",
            b"{\"requires\":1,\"apis\":{},\"serves\":{},\"more\":1}",
            b"{\"requires\":1,\"apis\":{\"obeya\":2.0},\"serves\":{}}",
            b"{\"requires\":\"1\",\"apis\":{},\"serves\":{}}",
            b"[]",
        ] {
            let got = fits(bad, SERVED);
            let problems = got.expect_err(&String::from_utf8_lossy(bad));
            assert_eq!(problems.len(), 1, "{problems:?}");
            assert!(
                problems[0].starts_with("its declaration does not read: "),
                "{problems:?}"
            );
        }
    }
}
