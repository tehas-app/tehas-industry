//! The fuzz surface (#3352): the body the `manifest_read` target of the
//! workspace in ../../../fuzz drives and the fixed-corpus test at the foot
//! of this module runs: a plugin's manifest, read as a repository's own
//! file and again as the file of a plugin in an annex package. The
//! default-off `fuzzing` feature names this module for the fuzz workspace,
//! and `test` for the corpus: a build for shipping leaves it out.

use crate::manifest::{self, Embedded, Kind, Manifest};
use serde_json::Value;

/// The annex and its release the embedded read is asked under.
const ANNEX: &str = "sample";
const RELEASE: &str = "1.2";

/// The body of the `manifest_read` target: both reads of the same bytes.
pub fn manifest_read(bytes: &[u8]) {
    let name = name_of(bytes);
    let plain = held(bytes, |b| {
        manifest::read(b, &name).map(|m| (m, Embedded::default()))
    });
    let embedded = held(bytes, |b| manifest::read_embedded(b, &name, ANNEX, RELEASE));
    for (m, _) in plain.iter().chain(&embedded) {
        assert_eq!(m.name, name, "a manifest of another name read");
    }
    assert!(
        plain.is_none() || embedded.is_none(),
        "one file read both with an annex claim and without"
    );
    if let Some((_, e)) = embedded {
        assert!(
            e.commit.is_none_or(|c| c.len() == 40
                && c.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))),
            "a commit that is none"
        );
    }
}

/// The name the file is read under: the one it carries, so that the rest of
/// it is reached, and a fixed one where it carries none.
fn name_of(bytes: &[u8]) -> String {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|v| v.get("name")?.as_str().map(str::to_string))
        .filter(|n| crate::is_name(n))
        .unwrap_or_else(|| "floorplan".into())
}

/// One read, held to what a caller relies on: a refusal gives reasons that
/// each print as one line, and what reads is whole and reads the same when
/// its JSON is written again.
fn held(
    bytes: &[u8],
    read: impl Fn(&[u8]) -> Result<(Manifest, Embedded), Vec<String>>,
) -> Option<(Manifest, Embedded)> {
    let got = match read(bytes) {
        Ok(got) => got,
        Err(why) => {
            assert!(!why.is_empty(), "a refusal gives no reason");
            for line in &why {
                assert!(
                    !line.is_empty() && !line.chars().any(char::is_control),
                    "a reason is no line: {line:?}"
                );
            }
            return None;
        }
    };
    assert!(
        bytes.len() <= manifest::BYTES_MAX,
        "a file over the cap read"
    );
    whole(&got.0);
    let value: Value = serde_json::from_slice(bytes).expect("what reads is JSON");
    let again = value.to_string();
    // A number may be written longer than it came.
    if again.len() <= manifest::BYTES_MAX {
        let (m, e) = read(again.as_bytes())
            .unwrap_or_else(|why| panic!("written again it is refused: {why:?}"));
        assert_eq!((settled(m), e), (settled(got.0.clone()), got.1.clone()));
    }
    Some(got)
}

/// The manifest without the JSON texts it keeps as they came: a fraction in
/// one may move by its last digit when it is written and read again.
fn settled(mut m: Manifest) -> Manifest {
    for module in m.wasm.iter_mut().chain(&mut m.view_wasm) {
        module.recipe = None;
    }
    for action in &mut m.actions {
        action.args = None;
    }
    m
}

/// The bounds and the shapes a caller takes from a manifest unasked.
fn whole(m: &Manifest) {
    for (n, max) in [
        (m.asks.len(), manifest::ASKS_MAX),
        (m.actions.len(), manifest::ACTIONS_MAX),
        (m.views.len(), manifest::VIEWS_MAX),
        (m.skills.len(), manifest::SKILLS_MAX),
    ] {
        assert!(n <= max, "{n} entries over {max}");
    }
    assert!(m.label.chars().count() <= manifest::LABEL_MAX);
    assert!(!m.label.chars().any(char::is_control), "{:?}", m.label);

    let adapter = m.adapter.as_ref();
    assert_eq!(m.kind == Kind::Adapter, adapter.is_some());
    let dist = m
        .driver
        .iter()
        .chain(m.views.iter().map(|v| &v.entry))
        .chain(m.hooks.iter().map(|h| &h.entry))
        .chain(m.wasm.iter().chain(&m.view_wasm).map(|w| &w.path))
        .chain(adapter.map(|a| &a.component));
    dist.for_each(|p| inside(p, "dist/"));
    m.skills.iter().for_each(|p| inside(p, "skills/"));
    for o in &m.origins {
        assert_eq!(manifest::origin_fault(&o.url), None, "{:?}", o.url);
    }
}

/// A path that stays under `root`, whoever joins it to a folder.
fn inside(path: &str, root: &str) {
    assert!(path.starts_with(root), "{path:?} is not under {root}");
    assert!(path.len() <= manifest::PATH_MAX, "{path:?} is over the cap");
    for part in path.split('/') {
        assert!(!part.is_empty() && part != "." && part != "..", "{path:?}");
        assert!(
            !part.chars().any(|c| c.is_control() || c == '\\'),
            "{path:?}"
        );
    }
}

#[cfg(test)]
mod corpora {
    //! The fixed corpus of #3352, run as an ordinary test: each file goes
    //! through the body the cargo-fuzz target drives, and reads or is
    //! refused as its name says.

    use super::{manifest_read, name_of, ANNEX, RELEASE};
    use crate::manifest;
    use std::path::PathBuf;

    #[test]
    fn the_manifest_read_corpus_reads_as_its_names_say() {
        let dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpora/manifest_read");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|why| panic!("the corpus of manifest_read must be checked in: {why}"))
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        let mut seen = [0; 3];
        for file in files {
            let bytes = std::fs::read(&file).unwrap();
            manifest_read(&bytes);
            let name = name_of(&bytes);
            let got = (
                manifest::read(&bytes, &name).is_ok(),
                manifest::read_embedded(&bytes, &name, ANNEX, RELEASE).is_ok(),
            );
            let stem = file.file_name().unwrap().to_str().unwrap();
            // A crash of a campaign, kept here under its hash, says nothing.
            let kinds = [("ok-", (true, false)), ("annex-", (false, true))];
            let kind = kinds.iter().position(|(front, _)| stem.starts_with(front));
            match kind {
                Some(i) => assert_eq!(
                    got,
                    kinds[i].1,
                    "{stem}: {:?}",
                    manifest::read(&bytes, &name)
                ),
                None if stem.starts_with("bad-") => assert_eq!(got, (false, false), "{stem}"),
                None => continue,
            }
            seen[kind.unwrap_or(2)] += 1;
        }
        assert!(seen.iter().all(|n| *n > 0), "a kind has no seed: {seen:?}");
    }
}
