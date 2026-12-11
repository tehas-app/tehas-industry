//! deploy/README.md, "Obeya from 2.0" (#2335): the guide walks a host
//! that runs Obeya from industry 2.0 to 2.1, and every command and name
//! it writes must be one this program has. The checks take each command
//! form from the section itself, its fenced lines and inline spans
//! among them, and hold it word for word to the CLI's own usage text,
//! with the commands of the program's own surface records serving the
//! forms 2.0's steps run; the forms each step must run come from the
//! usage lines that name them. 2.0's tables, the `[workshop]` obeya key
//! and 2.0's key variable come from the departures file lines tagged
//! #2263, the annex names and key from the settings' own annex module,
//! the annex tables, the list key and the workshop table from the
//! settings' fixture for the state after step 4, and the previous shared
//! layer from the layout's own credstore and the shared layer's own
//! name. The one literal this test copies is the `.previous` suffix:
//! industry-host builds it inside its private keep_previous, no public
//! item of industry-host gives it, and a new public one would raise the
//! architecture's public item count, so the suffix stands as the one
//! copy while the name it follows comes from the layout and the layer.
//! The section ends at the next heading of level one, two or three that
//! stands outside fenced code, since a `#` line within a fence is a
//! check block's own comment. The second test edits a copy of the
//! section in memory and shows each changed name, each invented command
//! and each step hidden behind an inserted heading is caught.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The repository root, seen from this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The guide's `### Obeya from 2.0` section: its heading to the next
/// heading of level one, two or three that stands outside fenced code,
/// or the file's end. The body's own first line is that heading.
fn guide_section() -> String {
    let readme = std::fs::read_to_string(root().join("deploy/README.md")).unwrap();
    let at = readme
        .find("### Obeya from 2.0")
        .expect("the guide has no Obeya from 2.0 heading");
    let body = bounded(&readme[at..]);
    assert!(!body.trim().is_empty(), "the section is empty");
    body
}

/// The section body cut where it ends: from the heading line on, up to
/// the first heading of level one, two or three that stands outside
/// fenced code, or the text's end. A `#` line within a fence is a check
/// block's own comment, not a heading, so the fenced `# expect 401
/// without the key` stays part of the section.
fn bounded(body: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut fenced = false;
    for line in body.lines().skip(1) {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced
            && (line.starts_with("# ") || line.starts_with("## ") || line.starts_with("### "))
        {
            break;
        }
        kept.push(line);
    }
    kept.join("\n")
}

/// The text on one line: the usage comes out of the binary filled to a
/// width, so a command's words can sit on two lines of it.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The section's text with its code spans' backticks gone, so a table
/// and the key under it read as one phrase where the guide holds both
/// within one span.
fn plain(text: &str) -> String {
    flat(&text.replace('`', ""))
}

/// A word of the text with its sentence's marks off the end: a name
/// grown longer is no longer the name, so names are compared whole.
fn whole(t: &str) -> &str {
    t.trim_end_matches(['.', ',', ';', ':'])
}

/// Whether the text holds this word as one whole token.
fn has_word(text: &str, word: &str) -> bool {
    text.split_whitespace().any(|t| whole(t) == word)
}

/// Whether the text holds these words as whole tokens, one beside the
/// next.
fn has_phrase(text: &str, words: &[&str]) -> bool {
    let toks: Vec<&str> = text.split_whitespace().map(whole).collect();
    toks.windows(words.len())
        .any(|w| w.iter().zip(words).all(|(a, b)| *a == *b))
}

/// The CLI's own usage text, as an unknown command prints it: the
/// binary's forms and the host's, in one answer that reads nothing.
fn usage() -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("not-a-command")
        .env("PATH", "")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(64), "{err}");
    assert!(err.starts_with("usage:"), "{err}");
    err
}

/// A usage token for whole word comparison: taken out of its brackets,
/// a list's trailing dots off, and the first alternative of a `a|b`
/// kept, since no step of the guide writes a choice.
fn norm(t: &str) -> String {
    t.trim_matches(|c| c == '[' || c == ']')
        .split('|')
        .next()
        .unwrap_or(t)
        .trim_end_matches('.')
        .to_owned()
}

/// Whether a usage token stands for a value the caller brings: a name
/// written in caps, like `DIR`, or a form in angle brackets. Such a
/// token matches whatever the guide's line holds in its place.
fn fills_slot(t: &str) -> bool {
    let t = norm(t);
    t.chars().any(|c| c.is_ascii_uppercase()) || t.starts_with('<')
}

/// Whether a usage token is a command word on its own: lower case and
/// digits only, with no bracket, flag or slot about it.
fn pure_word(t: &str) -> bool {
    !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Whether a guide token can still belong to a command: a command word
/// or a flag, so lower case, digits and dashes alone. A value, a path
/// or a name holds other characters, so a command's words end where one
/// begins.
fn command_word(t: &str) -> bool {
    pure_word(t)
        || (t.starts_with('-')
            && t.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
}

/// The CLI's usage text as command lines, each a sequence of tokens:
/// the binary's filled text and the host's table, read from the flat
/// text so a line the fill wrapped still reads as one. A command line
/// begins at each `industry` token; words before the first such token,
/// the `usage:` word among them, begin none.
fn usage_forms(usage: &str) -> Vec<Vec<String>> {
    let mut forms: Vec<Vec<String>> = Vec::new();
    for t in flat(usage).split_whitespace() {
        if t == "industry" {
            forms.push(vec![t.to_owned()]);
        } else if let Some(last) = forms.last_mut() {
            last.push(t.to_owned());
        }
    }
    forms
}

/// The forms each step of the section must run, named by the words of
/// the command and, where the step asks a flag by name, by that flag:
/// the guide's own steps. Each form's words come from the usage line
/// that holds them.
const NEEDS: [(&[&str], Option<&str>); 6] = [
    (&["annex", "apply"], None),
    (&["workshop", "create"], None),
    (&["init"], None),
    (&["upgrade"], Some("--version")),
    (&["settings", "check"], Some("--repo")),
    (&["secrets", "unset"], None),
];

/// The form the steps need of the command named by `words`, read from
/// its usage line: `industry`, the command's own words before the first
/// value, and the flag the step asks, taken from the line that carries
/// it. The flag of `Some` must stand on the line, for the step says so.
fn need_form(usage: &[Vec<String>], words: &[&str], flag: Option<&str>) -> String {
    let wanted: Vec<String> = std::iter::once("industry".to_owned())
        .chain(words.iter().map(|w| (*w).to_owned()))
        .collect();
    let lines: Vec<&Vec<String>> = usage
        .iter()
        .filter(|l| l.len() >= wanted.len() && l[..wanted.len()] == wanted[..])
        .collect();
    let with_flag = match flag {
        Some(flag) => lines
            .iter()
            .find(|l| l.iter().any(|t| norm(t) == flag))
            .copied(),
        None => None,
    };
    let line = with_flag
        .or(lines.first().copied())
        .unwrap_or_else(|| panic!("the CLI's usage text names no industry {}", words.join(" ")));
    let mut parts: Vec<&str> = vec!["industry"];
    parts.extend(
        line[1..]
            .iter()
            .take_while(|t| pure_word(t))
            .map(String::as_str),
    );
    if let Some(flag) = flag {
        if !line.iter().any(|t| norm(t) == flag) {
            panic!(
                "the usage line for industry {} names no {flag}",
                words.join(" ")
            );
        }
        parts.push(flag);
    }
    parts.join(" ")
}

/// Each span the prose holds between a pair of backticks: the guide's
/// inline code, where it names a command without a fence about it.
fn code_spans(text: &str) -> Vec<String> {
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('`') else {
            break;
        };
        spans.push(after[..close].to_owned());
        rest = &after[close + 1..];
    }
    spans
}

/// The command lines the section writes: each line of its fenced blocks
/// and each inline code span whose program is industry, with a `sudo`
/// and a `sudo -u USER` prefix off, the words taken to the last token
/// that reads as a command word. A line whose program is another's,
/// `git` and `incus` and `rm` and `systemctl` among them, names nothing
/// here, and neither does a token of another program's command that
/// reads as the word industry.
fn command_forms(section: &str) -> Vec<Vec<String>> {
    let mut forms: Vec<Vec<String>> = Vec::new();
    {
        let mut add = |candidate: String| {
            let mut words: Vec<&str> = candidate.split_whitespace().collect();
            if words.first().copied() == Some("sudo") {
                words.remove(0);
                if words.first().copied() == Some("-u") {
                    words.drain(..2.min(words.len()));
                }
            }
            if words.first().copied() != Some("industry") {
                return;
            }
            let form: Vec<String> = words
                .into_iter()
                .take_while(|t| command_word(t))
                .map(str::to_owned)
                .collect();
            if form.len() > 1 {
                forms.push(form);
            }
        };
        let mut fenced = false;
        let mut prose = String::new();
        for line in section.lines() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                continue;
            }
            if fenced {
                add(line.to_owned());
            } else {
                prose.push_str(line);
                prose.push('\n');
            }
        }
        for span in code_spans(&prose) {
            add(span);
        }
    }
    forms
}

/// The lines of the program's own record of what 2.1 departed from 2.0,
/// each one tagged with the issue that did it (#2263: Obeya became the
/// annex obeya, with no alias period), read past its kind to the words
/// it records. Only the tagged lines serve here: the guide walks that
/// one move.
fn departed(kind: &str) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(root().join("api/surface-2.1-departures.txt")).unwrap();
    text.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix(&format!("{kind} "))?;
            let (names, _) = rest.split_once("#2263")?;
            let words: Vec<String> = names.split_whitespace().map(str::to_owned).collect();
            (!words.is_empty()).then_some(words)
        })
        .collect()
}

/// The settings' own fixture for the state after step 4, as text.
fn fixture() -> String {
    std::fs::read_to_string(
        root().join("crates/settings/tests/fixtures/obeya-from-2.0/on-2.1/industry.toml"),
    )
    .unwrap()
}

/// The workshop's table of the settings: the plain header the fixture's
/// annex list stands under, read from the fixture the settings' tests
/// and the gate's hop run hold that state to.
fn workshop_table(fixture: &str) -> String {
    let quoted = format!("[\"{}\"]", settings::view::annex::NAME);
    let mut table = String::new();
    for line in fixture.lines() {
        let line = line.trim();
        if line
            .strip_prefix('[')
            .and_then(|r| r.strip_suffix(']'))
            .is_some_and(|inner| !inner.is_empty() && !inner.contains('.') && !inner.contains('"'))
        {
            table = line.to_owned();
        }
        if line
            .split_once('=')
            .is_some_and(|(_, value)| value.trim() == quoted)
        {
            assert!(
                !table.is_empty(),
                "the fixture's annex list stands under no plain table"
            );
            return table;
        }
    }
    panic!("the fixture writes no list naming the registry's annex");
}

/// Each name the guide writes that the program does not have, one
/// sentence each. Empty says guide and program agree.
fn gaps(guide_text: &str) -> Vec<String> {
    let guide = plain(guide_text);
    let usage = usage_forms(&usage());
    let mut gaps: Vec<String> = Vec::new();

    // The command forms the section writes, each against the CLI's own
    // usage text: the guide's words must stand on a usage line's tokens
    // word for word, a slot taking the value the guide's line brings. A
    // 2.0 step's command is right when the program's own records
    // departed it, for the section runs one on 2.0.
    let forms = command_forms(guide_text);
    assert!(!forms.is_empty(), "the section writes no industry command");
    let commands = departed("command");
    for form in &forms {
        let on_a_line = usage.iter().any(|line| {
            line.len() >= form.len()
                && line
                    .iter()
                    .zip(form.iter())
                    .all(|(u, g)| norm(u) == norm(g) || fills_slot(u))
        });
        let departed = commands.iter().any(|c| c == form);
        if !(on_a_line || departed) {
            gaps.push(format!(
                "the CLI's usage text names no {}, and the records did not depart it",
                form.join(" ")
            ));
        }
    }

    // The forms the steps need, each read from the usage line that
    // names it, and each one the guide must run.
    for (words, flag) in NEEDS {
        let form = need_form(&usage, words, flag);
        if !guide.contains(&form) {
            gaps.push(format!("the guide uses no {form}"));
        }
    }
    // The apply form names the registry's own annex.
    let apply = format!("industry annex apply {}", settings::view::annex::NAME);
    if !guide.contains(&apply) {
        gaps.push(format!("the guide uses no {apply}"));
    }

    // The two keys: 2.1's is the settings' annex module's own constant,
    // and 2.0's is the name the program's own surface records departed
    // from the 2.0 list, on a line of the #2263 move.
    if !has_word(&guide, settings::view::annex::ANNEX_OBEYA_KEY) {
        gaps.push(format!(
            "the guide uses no {}",
            settings::view::annex::ANNEX_OBEYA_KEY
        ));
    }
    let secrets: Vec<String> = departed("secret")
        .into_iter()
        .map(|w| w[0].clone())
        .collect();
    assert!(
        !secrets.is_empty(),
        "the record of the #2263 move departs no secret"
    );
    for name in secrets {
        if !has_word(&guide, &name) {
            gaps.push(format!("the guide uses no departed secret {name}"));
        }
    }

    // 2.0's names for Obeya, each against the program's own record of
    // what the #2263 move departed: the tables of the settings, and the
    // key under the workshop's own table, which the guide's step 2
    // takes out and step 4 writes again in 2.1's names.
    let tables: Vec<String> = departed("section")
        .into_iter()
        .map(|w| w[w.len() - 1].clone())
        .collect();
    assert!(
        tables.len() >= 3,
        "the record of the #2263 move names fewer than 2.0's three tables"
    );
    for table in tables {
        if !guide.contains(&table) {
            gaps.push(format!("the guide uses no departed table {table}"));
        }
    }
    let workshop = workshop_table(&fixture());
    if !guide.contains(&workshop) {
        gaps.push(format!("the guide uses no settings table {workshop}"));
    }
    for words in departed("setting") {
        if words.len() < 2 || words[1] != workshop {
            continue;
        }
        let key = words[words.len() - 1].clone();
        if !has_phrase(&guide, &[workshop.as_str(), key.as_str()]) {
            gaps.push(format!("the guide uses no key {workshop} {key}"));
        }
    }

    // The annex's tables and the list key, against the settings' own
    // names: the entry header from the settings' own builder, and the
    // rest from the fixture the settings' tests and the gate's hop run
    // hold the state after step 4 to.
    let entry = settings::view::annex::section(settings::view::annex::NAME, None);
    if !guide.contains(&entry) {
        gaps.push(format!("the guide uses no {entry}"));
    }
    let fixture = fixture();
    let mut tables = 0;
    for line in fixture.lines() {
        let line = line.trim();
        if line == entry || line.starts_with(&format!("{}.", entry.trim_end_matches(']'))) {
            tables += 1;
            if !guide.contains(line) {
                gaps.push(format!("the guide uses no settings table {line}"));
            }
        }
    }
    assert!(tables > 0, "the fixture writes no annex table");
    let quoted = format!("[\"{}\"]", settings::view::annex::NAME);
    let list_key = fixture
        .lines()
        .map(str::trim)
        .find_map(|l| {
            let (key, value) = l.split_once('=')?;
            (value.trim() == quoted).then(|| key.trim().to_owned())
        })
        .expect("the on-2.1 fixture writes no list naming the registry's annex");
    if !guide.contains(&format!("{list_key} =")) {
        gaps.push(format!("the guide sets no key {list_key}"));
    }

    // The previous copy of the shared layer, built from the layout's
    // own credstore and the shared layer's own name, with the one
    // copied suffix, the `.previous` industry-host keeps private.
    let previous = provision::layout::Layout::system()
        .credstore()
        .join(format!("{}.previous", provision::create::SHARED));
    if !guide.contains(&previous.display().to_string()) {
        gaps.push(format!("the guide names no {}", previous.display()));
    }
    gaps
}

/// The section as written holds every command and name the program has.
#[test]
fn obeya_from_2_0_names_only_names_the_program_has() {
    assert!(
        settings::view::annex::spec(settings::view::annex::NAME).is_some(),
        "the registry does not know its own annex name"
    );
    let gaps = gaps(&guide_section());
    assert!(gaps.is_empty(), "guide and program drift apart: {gaps:#?}");
}

/// The red proof, in memory: each scratch edit changes one name or one
/// command of the section, hides one step behind an inserted heading, or
/// drops one flag to a longer one, and each such change must be caught.
#[test]
fn a_changed_name_in_the_guide_is_caught() {
    let guide = guide_section();
    let usage = usage_forms(&usage());
    let list_key = {
        // The same key the checks take from the fixture, with its
        // assignment, so the edit writes over every use of it.
        let quoted = format!("[\"{}\"]", settings::view::annex::NAME);
        fixture()
            .lines()
            .map(str::trim)
            .find_map(|l| {
                let (key, value) = l.split_once('=')?;
                (value.trim() == quoted).then(|| key.trim().to_owned())
            })
            .expect("the on-2.1 fixture writes no list naming the registry's annex")
    };
    let previous = provision::layout::Layout::system()
        .credstore()
        .join(format!("{}.previous", provision::create::SHARED));
    let previous = previous.display().to_string();
    let entry = settings::view::annex::section(settings::view::annex::NAME, None);
    let plant = fixture()
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with(&format!("{}.", entry.trim_end_matches(']'))))
        .expect("the fixture writes no annex subtable")
        .to_owned();
    let table_2_0 = |n: usize| {
        let tables = departed("section");
        let t = &tables[n][tables[n].len() - 1];
        t.clone()
    };
    let secret = departed("secret")[0][0].clone();
    let workshop = workshop_table(&fixture());

    let edits: Vec<(&str, String, String)> = vec![
        (
            "the annex apply form",
            need_form(&usage, &["annex", "apply"], None),
            "industry annex deploy".to_owned(),
        ),
        (
            "the workshop create form",
            need_form(&usage, &["workshop", "create"], None),
            "industry workshop make".to_owned(),
        ),
        (
            "the init form",
            need_form(&usage, &["init"], None),
            "industry setup".to_owned(),
        ),
        (
            "the upgrade's version flag",
            need_form(&usage, &["upgrade"], Some("--version")),
            "industry upgrade --release".to_owned(),
        ),
        (
            "a longer flag",
            need_form(&usage, &["upgrade"], Some("--version")),
            "industry upgrade --versions".to_owned(),
        ),
        (
            "the settings check form",
            need_form(&usage, &["settings", "check"], Some("--repo")),
            "industry settings verify --repo".to_owned(),
        ),
        (
            "the secrets unset form",
            need_form(&usage, &["secrets", "unset"], None),
            "industry secrets remove".to_owned(),
        ),
        (
            "the annex key",
            settings::view::annex::ANNEX_OBEYA_KEY.to_owned(),
            "INDUSTRY_ANNEX_OTHER_KEY".to_owned(),
        ),
        ("the departed key", secret.clone(), format!("{secret}X")),
        // A renamed table keeps the old header as a prefix, so the
        // header's closing bracket has to go for the edit to bite.
        (
            "an annex table",
            plant.clone(),
            format!("{}s]", plant.trim_end_matches(']')),
        ),
        (
            "the annex entry",
            entry.clone(),
            format!("{}s]", entry.trim_end_matches(']')),
        ),
        ("2.0's table", table_2_0(0), "[obeyaX]".to_owned()),
        (
            "2.0's limits table",
            table_2_0(1),
            "[obeya.limitsX]".to_owned(),
        ),
        (
            "2.0's release table",
            table_2_0(2),
            "[obeya.releaseX]".to_owned(),
        ),
        (
            "the workshop table",
            workshop.clone(),
            "[workshops]".to_owned(),
        ),
        ("the annex list key", list_key, "annex_list =".to_owned()),
        (
            "the previous layer",
            previous.clone(),
            previous.replace(".previous", ".old"),
        ),
        (
            "step 8, behind an inserted heading",
            "8. Unset".to_owned(),
            "### Later still\n\n8. Unset".to_owned(),
        ),
    ];
    for (what, from, to) in edits {
        assert!(
            guide.contains(&from),
            "the edit of {what} finds nothing: {from}"
        );
        let edited = guide.replace(&from, &to);
        let found = gaps(&bounded(&edited));
        assert!(!found.is_empty(), "the edit of {what} was not caught");
    }
    // The 2.0 key under the workshop's table, where the guide writes
    // the table and the key within one code span.
    let keys: Vec<String> = departed("setting")
        .into_iter()
        .filter(|w| w.len() >= 2 && w[1] == workshop)
        .map(|w| w[w.len() - 1].clone())
        .collect();
    assert!(
        !keys.is_empty(),
        "the record of the #2263 move departs no key of the workshop's table"
    );
    for key in keys {
        let line = format!("`{workshop} {key}`");
        assert!(
            guide.contains(&line),
            "the edit of the 2.0 key under the workshop table finds nothing: {line}"
        );
        let found = gaps(&bounded(
            &guide.replace(&line, &format!("`{workshop} {key}X`")),
        ));
        assert!(
            !found.is_empty(),
            "the edit of the 2.0 key under the workshop table was not caught"
        );
    }
}
