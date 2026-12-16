//! deploy/README.md, "Obeya from 2.0" (#2335): the guide walks a host
//! that runs Obeya from industry 2.0 to 2.1, and every command and name
//! it writes must be one this program has. The checks take each name and
//! each command where it stands, not as a search for the name somewhere.
//! Every `industry` command of the section, a fenced line of either fence
//! kind, an inline span or plain prose, with a backslash continuation
//! joined onto its line, must stand on a line of the CLI's own usage text
//! token by token: the guide's tokens meet the line's literal words and
//! flags in order, a value slot takes a token that is not a flag, a flag
//! of the line keeps the value written beside it, required or bracketed,
//! and the rest of the guide's tokens go to the last slot of a line only
//! when the guide wrote that slot as a placeholder in angle brackets and
//! only optional parts of the line follow it, no flag of the line is
//! left between two tokens the guide wrote, no flag outside the line's
//! own, and no flag written with `=`, which the CLI matches whole. A
//! command written as its words alone names the command, and the line
//! may run on past it, as the host knows a flag's default. The section's commands of 2.0 are right when the
//! program's own records departed them. Each bracketed table `[...]`,
//! each backticked key, single word, table-with-key span and assignment,
//! each INDUSTRY_ word and each /etc or /var path of the section is
//! checked where it stands against the program's sources: the settings'
//! annex module for the annex name, its key and its entry, the settings'
//! fixture for the state after the guide's step 2 for the annex tables, the keys of
//! the entry and its plant table, the workshop table, the list key and
//! the state names read from the fixture folder,
//! the departures file for what the #2263 move retired (2.0's tables,
//! keys, the key variable and the command), the layout for the host's
//! paths, the containers module for the workshop's two secrets folders, and
//! the registry's spec for the plant's state folder. The annexes list
//! value must be the registry's annex, `[]` for a factory aside. The
//! section is found by its heading line, read from the settings' own
//! refusal sentence for 2.0's names, and it ends at the next heading of
//! level one, two or three or a setext underline that stands outside
//! fenced code; fences of backticks and of tildes are each closed by
//! their own kind, so a `#` line or an underline within a check block
//! stays part of the section. The body the checks read excludes the
//! heading line, and the checks bound what they are given, so the red
//! tests hand over an edited body once and nothing further is cut. The
//! second test edits a copy of the section in memory and shows each
//! changed name, each invented command, each renamed secret, table, key,
//! list value and path, each command split over two lines, each form
//! hidden in a tilde fence or in plain prose and each step hidden behind
//! an inserted heading is caught, one edit of one place at a time; a
//! `#` line inside a tilde fence must not cut the section.
//!
//! The literals this test copies, each itself held: the NEEDS commands
//! and flags, which need_form reads from the usage line that holds them
//! and panics when the usage text names them not; the words `industry
//! annex apply`, which the check of the applied annex name writes whole
//! beside the registry's name; the `#2263` tag that picks the lines of
//! that one move from the departures file, and the kinds `section`,
//! `setting`, `secret` and `command` that name what each line records;
//! the `### ` prefix that opens the section's heading, whose words the
//! settings' refusal sentence names; the words `industry`, `sudo` and
//! `-u` that begin a command; the two fence strings; the `INDUSTRY_`
//! prefix and the `/etc/` and `/var/` prefixes that tell which words of
//! the guide name a secret or a host path; the two TOML boolean words,
//! spelled as Rust spells a bool; the `.previous` suffix, which
//! industry-host builds inside its private keep_previous, no public item
//! of industry-host gives it, and a new public one would raise the
//! architecture's public item count, so the suffix stands as the one
//! copy while the name it follows comes from the layout and the layer;
//! the records the checks read from the tree, the departures file
//! `api/surface-2.1-departures.txt`, the settings' fixture for the state
//! after the guide's step 2 at
//! `crates/settings/tests/fixtures/obeya-from-2.0/on-2.1/industry.toml`,
//! and the fixture folder whose state names the guide quotes beside its
//! steps; and 2.0's release folder, which 2.1 keeps no record of
//! anywhere.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The repository root, seen from this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The two words of a TOML boolean, as Rust itself spells them.
fn bool_words() -> [String; 2] {
    [true.to_string(), false.to_string()]
}

/// 2.0 kept its own Obeya releases here, which is where a host that
/// goes back to 2.0 finds them again. 2.1 keeps nothing of the folder
/// and names it nowhere, so the guide's path for it is the one the test
/// copies; every other /etc or /var path is built from the program.
const KEEP_2_0_RELEASES: &str = "/var/lib/industry/obeya";

/// The heading line that opens the section. The settings' own refusal of
/// 2.0's names ends with the heading a 2.0 host is sent to, so the test
/// reads it from there rather than copying it: a rename of the guide or
/// of the refusal sentence is seen, and the copied part is only the
/// shape of the heading and the quote marks around the name.
fn guide_heading() -> String {
    let text = format!("[{}]\n", settings::view::annex::NAME);
    let why = settings::view::annex::pins(&text)
        .expect_err("2.0's section must be refused by the pins reader");
    let close = why
        .rfind('"')
        .expect("the refusal quotes the guide heading");
    let open = why[..close]
        .rfind('"')
        .expect("the refusal quotes the guide heading");
    let name = &why[open + 1..close];
    assert!(
        name.split_whitespace().count() >= 2,
        "the refusal quotes no heading: {why}"
    );
    format!("### {name}")
}

/// The guide's `### Obeya from 2.0` section: the lines past its heading
/// to the next heading of level one, two or three, or a setext underline,
/// that stands outside fenced code, or the file's end. The heading is
/// found as a whole line, so a demoted heading or a passing mention of
/// the words is not the section. The body excludes the heading line.
fn guide_section() -> String {
    let readme = std::fs::read_to_string(root().join("deploy/README.md")).unwrap();
    let body = section_of(&readme, &guide_heading())
        .expect("the guide has no Obeya from 2.0 heading on a line of its own");
    assert!(!body.trim().is_empty(), "the section is empty");
    body
}

/// The lines of a text past the line that is exactly this heading,
/// bounded as the section, as `Some`; `None` when no line of the text is
/// the heading, so a demoted heading or a passing mention of the words
/// is not the section.
fn section_of(text: &str, heading: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|l| *l == heading)?;
    Some(bounded(&lines[at + 1..].join("\n")))
}

/// Whether a trimmed line is an ATX heading of level one, two or three.
fn is_atx(trim: &str) -> bool {
    let hashes = trim.bytes().take_while(|b| *b == b'#').count();
    (1..=3).contains(&hashes) && matches!(trim.as_bytes().get(hashes), None | Some(b' '))
}

/// Whether a trimmed line is a setext underline: a line of nothing but
/// `=` or nothing but `-`.
fn is_underline(trim: &str) -> bool {
    !trim.is_empty() && (trim.chars().all(|c| c == '=') || trim.chars().all(|c| c == '-'))
}

/// The section body cut where it ends: up to the first heading of level
/// one, two or three, or a setext underline, that stands outside fenced
/// code, or the text's end. A fence opens with three backticks or three
/// tildes, with any info string, and closes only with its own kind, so a
/// `#` line or an underline within a check block stays part of the
/// section. The cut is idempotent: bounding an already bounded body cuts
/// nothing, for it holds no heading line of its own.
fn bounded(body: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut fence: Option<&str> = None;
    for line in body.lines() {
        let trim = line.trim_start();
        match fence {
            None => {
                if trim.starts_with("```") {
                    fence = Some("```");
                } else if trim.starts_with("~~~") {
                    fence = Some("~~~");
                } else if is_atx(trim) {
                    break;
                } else if is_underline(trim) && kept.last().is_some_and(|p| !p.trim().is_empty()) {
                    // The heading's text is the line the underline marks:
                    // the section ends before both.
                    kept.pop();
                    break;
                }
                kept.push(line);
            }
            Some(kind) => {
                if trim.starts_with(kind) {
                    fence = None;
                }
                kept.push(line);
            }
        }
    }
    kept.join("\n")
}

/// The section's lines with each backslash continuation joined onto the
/// line before it, so a command the author wrapped still reads as one.
fn joined(section: &str) -> Vec<String> {
    let raw: Vec<&str> = section.lines().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let mut line = raw[i].to_owned();
        while line.ends_with('\\') && i + 1 < raw.len() {
            line.pop();
            i += 1;
            line.push(' ');
            line.push_str(raw[i].trim());
        }
        lines.push(line);
        i += 1;
    }
    lines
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
/// the binary's filled text and the host's, read from the flat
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

/// The section's text outside fenced code of either kind: the fence
/// lines and what they hold are left out, so a span is read where the
/// guide holds it between backticks and a bare command is read where the
/// prose holds it in the clear.
fn prose_text(section: &str) -> String {
    let mut prose = String::new();
    let mut fence: Option<&str> = None;
    for line in joined(section) {
        let trim = line.trim_start();
        match fence {
            None => {
                if trim.starts_with("```") {
                    fence = Some("```");
                } else if trim.starts_with("~~~") {
                    fence = Some("~~~");
                } else {
                    prose.push_str(&line);
                    prose.push('\n');
                }
            }
            Some(kind) => {
                if trim.starts_with(kind) {
                    fence = None;
                }
            }
        }
    }
    prose
}

/// One candidate command line into the forms: the `sudo` and `sudo -u
/// USER` prefixes off, and the words kept only when the program is
/// industry's. A line whose program is another's, `git` and `incus` and
/// `rm` and `systemctl` among them, names nothing here, and neither does
/// a token of another program's command that reads as the word industry.
fn add_form(candidate: &str, forms: &mut Vec<Vec<String>>) {
    let mut words: Vec<&str> = candidate.split_whitespace().collect();
    if words.first().copied() == Some("sudo") {
        words.remove(0);
        if words.first().copied() == Some("-u") {
            words.drain(..2.min(words.len()));
        }
    }
    if words.first().copied() != Some("industry") || words.len() < 2 {
        return;
    }
    forms.push(words.iter().map(|t| (*t).to_string()).collect());
}

/// The command lines the section writes, each as the tokens the guide
/// holds: every line of its fenced blocks of either kind, every inline
/// code span whose program is industry's, and every command of the plain
/// prose that begins at `sudo` or at the program's own word, its run of
/// command words taken to the first token that reads as a value.
fn command_forms(section: &str) -> Vec<Vec<String>> {
    let mut forms: Vec<Vec<String>> = Vec::new();
    let mut fence: Option<&str> = None;
    for line in joined(section) {
        let trim = line.trim_start();
        match fence {
            None => {
                if trim.starts_with("```") {
                    fence = Some("```");
                } else if trim.starts_with("~~~") {
                    fence = Some("~~~");
                }
            }
            Some(kind) => {
                if trim.starts_with(kind) {
                    fence = None;
                } else {
                    add_form(&line, &mut forms);
                }
            }
        }
    }
    let prose = prose_text(section);
    for span in code_spans(&prose) {
        add_form(&span, &mut forms);
    }
    // A command in the plain prose is told from the noun: it is brought
    // as `sudo` brings the host's commands, or it reads as a command,
    // two command words after the program's own word or a flag among
    // them. "the release this industry names" is the second case's
    // silence, a step written in the clear the first.
    let toks: Vec<&str> = prose.split_whitespace().collect();
    let mut k = 0;
    while k < toks.len() {
        let mut j = k;
        let brought = toks[j] == "sudo";
        if brought {
            j += 1;
        }
        if j < toks.len() && toks[j] == "industry" {
            let mut form = vec!["industry".to_owned()];
            let mut m = j + 1;
            while m < toks.len() && command_word(toks[m]) {
                form.push(toks[m].to_owned());
                m += 1;
            }
            if form.len() > 2 || (brought && form.len() > 1) {
                forms.push(form);
            }
            k = m;
        } else {
            k += 1;
        }
    }
    forms
}

/// Whether the form stands on this usage line token by token: the line's
/// literal words and flags, and its slots filled by tokens that are not
/// flags, meet the guide's tokens in order, an optional part of the line
/// may go unwritten while the host knows its default, and a required
/// word may not be skipped where the guide wrote on. A flag of the line
/// with the value slot written beside it is one unit, whether the flag
/// is required or stands within a bracket: when the form leaves the flag
/// out, the value of that flag is left out with it, and when the form
/// keeps the flag, the value must follow it, a token that is not a flag.
/// So a value slot is filled only right after its own flag. The last
/// slot of a line takes the rest of the guide's tokens when only
/// optional parts follow it, and only when the guide wrote that slot as
/// a placeholder in angle brackets, for the guide's `<your clone>` holds
/// two words: a value with no flag before it fills no slot. A line may
/// run on past the form only where the form ends: words of the line the
/// guide gave no token for are the host's defaults, a token of the guide
/// the line has no place for is not. A flag written with `=` is refused,
/// as the CLI matches its flags whole.
fn matches_line(form: &[String], line: &[String]) -> bool {
    if form.iter().any(|t| t.starts_with('-') && t.contains('=')) {
        return false;
    }
    let mut i = 0;
    // Whether the line stands inside a bracketed group whose flag the
    // form left out: the value written in the same brackets is left out
    // with the flag, so it asks no token of the form. A token that
    // closes a bracket ends the state, so it cannot outlive the group it
    // belongs to.
    let mut value_left_out = false;
    for (n, t) in line.iter().enumerate() {
        if i == form.len() {
            break;
        }
        let word = norm(t);
        if word.is_empty() {
            // An alternative bar of the usage text: no guide step writes
            // a choice, so it asks no token.
            continue;
        }
        let optional = t.contains('[') || t.contains(']');
        if fills_slot(t) {
            if value_left_out {
                if t.contains(']') {
                    value_left_out = false;
                }
                continue;
            }
            if form[i].starts_with('-') {
                return false;
            }
            i += 1;
            let tail_all_optional = line[n + 1..]
                .iter()
                .all(|rest| rest.contains('[') || rest.contains(']') || norm(rest).is_empty());
            if !optional && tail_all_optional && form[i - 1].starts_with('<') {
                // The rest of the tokens belong to the same placeholder
                // the slot just took, as the guide's `<your clone>` holds
                // two words. A token the line has no unbracketed place
                // for fills nothing here, so a value written without its
                // flag is refused.
                while i < form.len() {
                    if form[i].starts_with('-') {
                        return false;
                    }
                    i += 1;
                }
            }
        } else if word == form[i] {
            i += 1;
            value_left_out = false;
            if word.starts_with('-') && line.get(n + 1).is_some_and(|next| fills_slot(next)) {
                // The flag owns the value slot written right after it:
                // a kept flag must come with its value, whether the flag
                // is required or stands within a bracket.
                if i == form.len() || form[i].starts_with('-') {
                    return false;
                }
            }
        } else if !optional {
            return false;
        } else if t.contains(']') {
            // The group whose flag was left out closes here: its skip
            // state ends with the group.
            value_left_out = false;
        } else if t.contains('[') {
            // The form left this bracketed flag out: its value, written
            // in the same brackets after it, goes with the flag.
            value_left_out = true;
        }
    }
    i == form.len()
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

/// The settings' own fixture for the state after the guide's step 2, as
/// text.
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

/// The entry header of the registry's annex, and the headers of its
/// tables, as the fixture writes them: the names the guide's brackets
/// must be among.
fn annex_tables() -> Vec<String> {
    let entry = settings::view::annex::section(settings::view::annex::NAME, None);
    let prefix = format!("{}.", entry.trim_end_matches(']'));
    let mut tables: Vec<String> = Vec::new();
    for line in fixture().lines() {
        let line = line.trim();
        if line == entry || (line.starts_with(&prefix) && line.ends_with(']')) {
            tables.push(line.to_owned());
        }
    }
    assert!(
        tables.len() > 1,
        "the fixture writes no annex table beside the entry"
    );
    tables
}

/// The keys of the annex's entry and its plant's table, as the fixture
/// writes them: the names a backticked key of the guide must be among.
fn annex_keys() -> Vec<String> {
    let entry = settings::view::annex::section(settings::view::annex::NAME, None);
    let prefix = format!("{}.", entry.trim_end_matches(']'));
    let mut table = String::new();
    let mut keys: Vec<String> = Vec::new();
    for line in fixture().lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') && !line.starts_with("[[") {
            table = line.to_owned();
        } else if (table == entry || table.starts_with(&prefix))
            && let Some((key, _)) = line.split_once('=')
        {
            keys.push(key.trim().to_owned());
        }
    }
    assert!(
        keys.len() > 4,
        "the fixture's annex entry and plant table write too few keys"
    );
    keys
}

/// The names of the states the settings' fixtures hold for this move,
/// read from the fixture folder itself: the words the guide quotes for
/// the states beside its steps.
fn state_names() -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(root().join("crates/settings/tests/fixtures/obeya-from-2.0"))
            .expect("the settings hold no fixtures for this move")
            .map(|e| {
                e.expect("a state of the fixtures")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
    names.sort();
    assert!(names.len() >= 4, "the fixtures hold no states");
    names
}

/// The name a guide span may write bare: one lowercase word, a key, the
/// annex's name or a boolean, each of which the program holds.
fn bare_word(t: &str) -> bool {
    let mut chars = t.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Every bracketed table of the text, in brackets as written: a bracket
/// whose inside is a table's name. A list of words is quoted, brackets
/// about a quoted word are the list's own, and brackets about an
/// alternative or a placeholder are the usage text's, not the guide's.
fn bracket_tables(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '[' {
            i += 1;
            continue;
        }
        let end = (i + 1..chars.len()).find(|&j| chars[j] == ']' || chars[j] == '[');
        let Some(end) = end else { break };
        if chars[end] == ']' {
            let inner: String = chars[i + 1..end].iter().collect();
            if !inner.is_empty()
                && inner
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            {
                out.push(format!("[{inner}]"));
            }
        }
        i = end + 1;
    }
    out
}

/// Every word of the text that names an industry secret: a maximal run
/// of capitals and underscores that begins with the prefix the key names
/// share. The prefix itself is the copied tell of the rule.
fn secret_words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut run = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_uppercase() || c == '_' {
            run.push(c);
        } else {
            if run.len() > "INDUSTRY_".len() && run.starts_with("INDUSTRY_") {
                out.push(run.clone());
            }
            run.clear();
        }
    }
    out
}

/// Every path of the text under /etc or /var: a whitespace-bounded token
/// that begins there, with the sentence's marks and the backticks about
/// it off. The two prefixes are the copied tell of the rule.
fn host_paths(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|t| t.trim_matches(['`', '.', ',', ';', ':', '(', ')']))
        .filter(|t| t.starts_with("/etc/") || t.starts_with("/var/"))
        .map(str::to_owned)
        .collect()
}

/// Each name the guide writes that the program does not have, one
/// sentence each. Empty says guide and program agree.
fn gaps(guide_text: &str) -> Vec<String> {
    let section = bounded(guide_text);
    let guide = plain(&section);
    let usage = usage_forms(&usage());
    let mut gaps: Vec<String> = Vec::new();
    let name = settings::view::annex::NAME;

    // The command forms the section writes, each against the CLI's own
    // usage text: the guide's tokens must stand on a usage line's tokens
    // token for token, no value slot filled by a flag, no extra flag, no
    // flag written with `=`. A 2.0 step's command is right when the
    // program's own records departed it, for the section runs one on 2.0.
    let forms = command_forms(&section);
    assert!(!forms.is_empty(), "the section writes no industry command");
    let commands = departed("command");
    for form in &forms {
        let on_a_line = usage.iter().any(|line| matches_line(form, line));
        let departed = commands.iter().any(|c| c == form);
        if !(on_a_line || departed) {
            gaps.push(format!(
                "the CLI's usage text names no {}, and the records did not depart it",
                form.join(" ")
            ));
        }
        // The apply form names the registry's own annex, once and only.
        if form.len() > 3
            && form[0] == "industry"
            && form[1] == NEEDS[0].0[0]
            && form[2] == NEEDS[0].0[1]
            && form[3] != name
        {
            gaps.push(format!(
                "the guide's industry {} {} names {}, not the registry's {name}",
                NEEDS[0].0[0], NEEDS[0].0[1], form[3]
            ));
        }
    }

    // The forms the steps need, each read from the usage line that
    // names it, and each one the guide must run. The occurrence rule
    // above holds each written form to its line, so a step that drops a
    // flag while another step keeps it is caught there.
    for (words, flag) in NEEDS {
        let form = need_form(&usage, words, flag);
        if !guide.contains(&form) {
            gaps.push(format!("the guide uses no {form}"));
        }
    }
    // The apply form names the registry's own annex.
    let apply = format!("industry annex apply {name}");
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
    for secret in &secrets {
        if !has_word(&guide, secret) {
            gaps.push(format!("the guide uses no departed secret {secret}"));
        }
    }

    // 2.0's names for Obeya, each against the program's own record of
    // what the #2263 move departed: the tables of the settings, and the
    // key under the workshop's own table, which the person takes out by
    // hand in the guide's step 1 and writes again in 2.1's names in step 2.
    let tables_2_0: Vec<String> = departed("section")
        .into_iter()
        .map(|w| w[w.len() - 1].clone())
        .collect();
    assert!(
        tables_2_0.len() >= 3,
        "the record of the #2263 move names fewer than 2.0's three tables"
    );
    for table in &tables_2_0 {
        if !guide.contains(table) {
            gaps.push(format!("the guide uses no departed table {table}"));
        }
    }
    let workshop = workshop_table(&fixture());
    if !guide.contains(&workshop) {
        gaps.push(format!("the guide uses no settings table {workshop}"));
    }
    let setting_keys: Vec<String> = departed("setting")
        .into_iter()
        .map(|w| w[w.len() - 1].clone())
        .collect();
    let workshop_key: Vec<String> = departed("setting")
        .into_iter()
        .filter(|w| w.len() >= 2 && w[1] == workshop)
        .map(|w| w[w.len() - 1].clone())
        .collect();
    assert!(
        !workshop_key.is_empty(),
        "the record of the #2263 move departs no key of the workshop's table"
    );
    for key in &workshop_key {
        if !has_phrase(&guide, &[workshop.as_str(), key.as_str()]) {
            gaps.push(format!("the guide uses no key {workshop} {key}"));
        }
    }

    // The annex's tables and the list key, against the settings' own
    // names: the entry header from the settings' own builder, and the
    // rest from the fixture the settings' tests and the gate's hop run
    // hold the state after the guide's step 2 to.
    let entry = settings::view::annex::section(name, None);
    if !guide.contains(&entry) {
        gaps.push(format!("the guide uses no {entry}"));
    }
    let fixture_text = fixture();
    let mut tables = 0;
    for line in fixture_text.lines() {
        let line = line.trim();
        if line == entry || line.starts_with(&format!("{}.", entry.trim_end_matches(']'))) {
            tables += 1;
            if !guide.contains(line) {
                gaps.push(format!("the guide uses no settings table {line}"));
            }
        }
    }
    assert!(tables > 0, "the fixture writes no annex table");
    let quoted = format!("[\"{name}\"]");
    let list_key = fixture_text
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
    let layout = provision::layout::Layout::system();
    let previous = layout
        .credstore()
        .join(format!("{}.previous", provision::create::SHARED));
    if !guide.contains(&previous.display().to_string()) {
        gaps.push(format!("the guide names no {}", previous.display()));
    }

    // Each name where the guide writes it, against the program's own
    // names. The tables the guide brackets must each be one the program
    // has: 2.0's three, the annex's entry and tables, and the workshop's.
    let mut known_tables = tables_2_0.clone();
    known_tables.extend(annex_tables());
    known_tables.push(workshop.clone());
    for table in bracket_tables(&section) {
        if !known_tables.contains(&table) {
            gaps.push(format!(
                "the guide brackets {table}, which is no table the program has"
            ));
        }
    }

    // The keys the guide may write bare or under a table: the annex
    // entry's and its plant's, read from the fixture, the list key, the
    // annex's own name, 2.0's departed keys, and the two booleans.
    let mut known_names = annex_keys();
    known_names.push(list_key.clone());
    known_names.push(name.to_owned());
    known_names.extend(setting_keys.clone());
    known_names.extend(bool_words());
    known_names.extend(state_names());
    for word in secret_words(&section) {
        let known = word == settings::view::annex::ANNEX_OBEYA_KEY || secrets.contains(&word);
        if !known {
            gaps.push(format!(
                "the guide names {word}, which is no secret the program has"
            ));
        }
    }
    let mut known_paths = vec![
        layout.settings().display().to_string(),
        layout.credstore().display().to_string(),
        layout.annex_releases(name).display().to_string(),
        previous.display().to_string(),
        Path::new(service_containers::workshop::SECRETS)
            .join(secrets[0].as_str())
            .display()
            .to_string(),
        service_containers::workshop::KEYS.to_owned(),
        KEEP_2_0_RELEASES.to_owned(),
    ];
    known_paths.push(
        settings::view::annex::spec(name)
            .expect("the registry knows its own annex")
            .state
            .to_owned(),
    );
    for path in host_paths(&section) {
        if !known_paths.contains(&path) {
            gaps.push(format!(
                "the guide names the path {path}, which is no path of the program's"
            ));
        }
    }
    let expected_list = format!("[{name:?}]");
    for span in code_spans(&prose_text(&section)) {
        let span = span.trim();
        if let Some((key, value)) = span.split_once('=') {
            let key = key.trim();
            if bare_word(key) && !known_names.contains(&key.to_owned()) {
                gaps.push(format!(
                    "the guide sets a key {key}, which is no key the program has"
                ));
            }
            let value = value.trim();
            if value.starts_with('[') && value != "[]" && value != expected_list {
                gaps.push(format!(
                    "the guide's list {value} is neither {expected_list} nor empty"
                ));
            }
        } else if bare_word(span) {
            if !known_names.contains(&span.to_owned()) {
                gaps.push(format!(
                    "the guide writes {span} as a name, which the program does not have"
                ));
            }
        } else if let Some((_, word)) = span.rsplit_once(']') {
            // A table with its key within one span, as the section's intro writes it.
            let word = word.trim();
            if bare_word(word) && !known_names.contains(&word.to_owned()) {
                gaps.push(format!(
                    "the guide writes the key {word} under a table, and the program has no such key"
                ));
            }
        }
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
/// Each edit stands for one place of the section, so a name that is
/// written twice and changed in one place is caught as much as one that
/// is written once.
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
            "step 6, behind an inserted heading",
            "6. Unset".to_owned(),
            "### Later still\n\n6. Unset".to_owned(),
        ),
        // One site of a name that stands twice: the occurrence, not the
        // name somewhere, must answer for it.
        (
            "the plant key pool, one place",
            "`pool`".to_owned(),
            "`pools`".to_owned(),
        ),
        (
            "the entry key url, one place",
            "`url`".to_owned(),
            "`uri`".to_owned(),
        ),
        (
            "the annexes list value",
            "annexes = [\"obeya\"]".to_owned(),
            "annexes = [\"obeya-annex\"]".to_owned(),
        ),
        (
            "the factory's empty list key",
            "annexes = []".to_owned(),
            "annex = []".to_owned(),
        ),
        (
            "a flag in the unset slot",
            format!("sudo industry secrets unset {secret}"),
            format!("sudo industry secrets unset --force {secret}"),
        ),
        (
            "a flag in the repo slot, both",
            "industry settings check --repo <your clone>".to_owned(),
            "industry settings check --repo --strict <your clone>".to_owned(),
        ),
        (
            "the version flag with =",
            "sudo industry upgrade --version v2.1.0".to_owned(),
            "sudo industry upgrade --version=v2.1.0".to_owned(),
        ),
        (
            "the hand path's obeya line, one place",
            "and the `obeya` line under".to_owned(),
            "and the `obeyah` line under".to_owned(),
        ),
        (
            "step 2's workshop table, one place",
            "Under `[workshop]`, write".to_owned(),
            "Under `[workshops]`, write".to_owned(),
        ),
    ];
    for (what, from, to) in edits {
        assert!(
            guide.contains(&from),
            "the edit of {what} finds nothing: {from}"
        );
        let edited = guide.replace(&from, &to);
        let found = gaps(&edited);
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
        let found = gaps(&guide.replace(&line, &format!("`{workshop} {key}X`")));
        assert!(
            !found.is_empty(),
            "the edit of the 2.0 key under the workshop table was not caught"
        );
    }
}

/// Edits that twist the guide against the program, each in the section
/// as written: every one of them must be caught, and the `#` line within
/// a tilde fence must leave the section whole. The probe at the end
/// holds the other side of the match: a form the CLI itself takes must
/// stand on its usage line.
#[test]
fn the_hostile_edits_of_the_guide_are_caught() {
    let guide = guide_section();
    let s4 = "   To go back to 2.0 after this step";
    let edits: Vec<(&str, String, String)> = vec![
        (
            "the settings check command word",
            "industry settings check".into(),
            "industry settings verify".into(),
        ),
        (
            "the secrets unset command word",
            "industry secrets unset".into(),
            "industry secrets remove".into(),
        ),
        (
            "the workshop table bracket",
            "[workshop]".into(),
            "[workshops]".into(),
        ),
        (
            "2.0's limits table name",
            "`[obeya.limits]`".into(),
            "`[obeya.limit]`".into(),
        ),
        (
            "2.0's release table name",
            "`[obeya.release]`".into(),
            "`[obeya.releases]`".into(),
        ),
        (
            "2.0's table in the hand path sentence",
            "takes `[obeya]`".into(),
            "takes `[obeyah]`".into(),
        ),
        (
            "a heading inserted before step 6",
            "6. Unset".into(),
            "### After the move\n\n6. Unset".into(),
        ),
        (
            "a longer version flag in step 1's fence",
            "upgrade --version v2".into(),
            "upgrade --versions v2".into(),
        ),
        (
            "step 2 drops the --repo flag",
            format!("   industry settings check --repo <your clone>\n   ```\n\n{s4}"),
            format!("   industry settings check <your clone>\n   ```\n\n{s4}"),
        ),
        (
            "the step 6 command's secret renamed while the prose keeps it",
            "sudo industry secrets unset INDUSTRY_OBEYA_KEY\n".into(),
            "sudo industry secrets unset INDUSTRY_OBEYA_KEYS\n".into(),
        ),
        (
            "a tilde fence hides a longer version flag",
            "   ```\n   sudo industry upgrade --version v2.1.0\n   ```".into(),
            "   ~~~\n   sudo industry upgrade --versions v2.1.0\n   ~~~".into(),
        ),
        (
            "a fence with an info string hides a longer version flag",
            "   ```\n   sudo industry upgrade --version v2.1.0\n   ```".into(),
            "   ```sh\n   sudo industry upgrade --versions v2.1.0\n   ```".into(),
        ),
        (
            "an inline span writes a command the CLI has not",
            "by 2.1's command,".into(),
            "by 2.1's command `industry annex deploy obeya`,".into(),
        ),
        (
            "a command the CLI has not, written in plain prose",
            "by 2.1's command,".into(),
            "by 2.1's command, sudo industry annex deploy obeya,".into(),
        ),
        (
            "the step 2 check split over two lines with a wrong flag",
            format!("   industry settings check --repo <your clone>\n   ```\n\n{s4}"),
            format!("   industry settings check \\\n     --repos <your clone>\n   ```\n\n{s4}"),
        ),
        (
            "a setext heading before step 6",
            "6. Unset".into(),
            "After the move\n--------------\n\n6. Unset".into(),
        ),
        (
            "the apply of step 5 names another annex in a second span",
            "by 2.1's command,".into(),
            "by 2.1's command `industry annex apply obeyah`,".into(),
        ),
        (
            "the upgrade tag without its flag, at a second site",
            "downgrade with them stops before anything changes.".into(),
            "downgrade with them stops before anything changes: `sudo industry upgrade v2.0.5`."
                .into(),
        ),
    ];
    for (what, from, to) in edits {
        assert!(
            guide.contains(&from),
            "the edit {what} finds nothing: {from}"
        );
        let edited = guide.replace(&from, &to);
        let found = gaps(&edited);
        assert!(!found.is_empty(), "the edit {what} was not caught");
    }
    // The same match must hold what the CLI itself accepts. Step 3's
    // upgrade stands on the usage line with the version between the two
    // flags; a form that leaves the version out must still stand on it,
    // with the flag that follows the version. Filling that flag into
    // the left-out version's slot would refuse the CLI's own form.
    let usage = usage_forms(&usage());
    let force: Vec<String> = "industry upgrade --force"
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    assert!(
        usage.iter().any(|line| matches_line(&force, line)),
        "the match refuses industry upgrade --force, a form the CLI takes"
    );
    // The same `#` line within a tilde fence is a check block's own
    // comment: the fence must be tracked, and the section must not be
    // cut where the fence holds the line.
    let from = "6. Unset".to_owned();
    let to = "~~~\n### not a heading\n~~~\n\n6. Unset".to_owned();
    assert!(
        guide.contains(&from),
        "the tilde fence edit finds nothing: {from}"
    );
    let edited = guide.replace(&from, &to);
    let kept = bounded(&edited);
    assert!(kept.contains("6. Unset"), "the tilde fence cut the section");
    let found = gaps(&edited);
    assert!(
        found.is_empty(),
        "the tilde fence edit, which changes no name, was caught: {found:#?}"
    );
}

/// The matcher's own laws, both sides, so a law fails when the matcher
/// that keeps it is relaxed: a form that keeps a flag yet drops the
/// value the usage line writes beside it is refused, a value with no
/// flag of its own fills no slot, the skip state of a left-out group
/// ends at that group, and each form the CLI itself takes stands on its
/// line. Each refused form written into the guide as its own step is
/// caught there too, and the guide as written keeps no gap. The probe of
/// the skip state reads a fabricated line, for no usage line of the CLI
/// holds that shape today: the choice group ends on a flag token, and
/// only a required slot after it shows the state did not leak.
#[test]
fn the_matcher_refuses_dropped_flag_values_and_takes_the_forms_the_cli_takes() {
    let toks = |s: &str| {
        s.split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<String>>()
    };
    let usage = usage_forms(&usage());
    for form in [
        "industry upgrade --version",
        "industry settings check --repo",
        "industry upgrade --force --project",
        "industry bootstrap u@h v2.1.0",
    ] {
        let form = toks(form);
        assert!(
            !usage.iter().any(|line| matches_line(&form, line)),
            "the match takes {}, a form the CLI refuses",
            form.join(" ")
        );
    }
    for form in [
        "industry upgrade --force",
        "industry upgrade --project p",
        "industry upgrade --version v2.1.0 --force",
        "industry settings check --repo <your clone>",
        "industry upgrade --version v2.1.0",
        "industry init",
        "industry upgrade",
    ] {
        let form = toks(form);
        assert!(
            usage.iter().any(|line| matches_line(&form, line)),
            "the match refuses {}, a form the CLI takes",
            form.join(" ")
        );
    }
    // The left-out group whose closing token is a flag must end the
    // skip state there, so the required slot written after the group
    // still asks its token of the form. The CLI has no such line today,
    // so the law is held to this one.
    let form = toks("industry probe DIR");
    let line: Vec<String> = ["industry", "probe", "[--json", "|", "--line]", "DIR"]
        .iter()
        .map(|t| (*t).to_owned())
        .collect();
    assert!(
        matches_line(&form, &line),
        "the skip state of the left-out group outlived it and left the last slot unfilled"
    );
    // Each refused form written into the guide as its own step must be
    // caught where it stands.
    let guide = guide_section();
    let edits: Vec<(&str, String, String)> = vec![
        (
            "the version flag kept with its tag dropped, in prose",
            "downgrade with them stops before anything changes.".into(),
            "downgrade with them, `sudo industry upgrade --version` with 2.0's tag, stops before anything changes.".into(),
        ),
        (
            "the version flag kept with its tag dropped, in step 1's fence",
            "   sudo industry upgrade --version v2.1.0\n".into(),
            "   sudo industry upgrade --version\n".into(),
        ),
        (
            "the repo flag kept with its directory dropped, in prose",
            "Check your clone with 2.1's program, then merge".into(),
            "Check your clone with 2.1's program (`industry settings check --repo`), then merge".into(),
        ),
        (
            "the project flag kept with its name dropped after --force, in prose",
            "downgrade with them stops before anything changes.".into(),
            "downgrade with them, `sudo industry upgrade --force --project`, stops before anything changes.".into(),
        ),
    ];
    for (what, from, to) in edits {
        assert!(
            guide.contains(&from),
            "the edit {what} finds nothing: {from}"
        );
        let found = gaps(&guide.replace(&from, &to));
        assert!(!found.is_empty(), "the edit {what} was not caught");
    }
    let found = gaps(&guide);
    assert!(
        found.is_empty(),
        "guide and program drift apart: {found:#?}"
    );
}

/// The section stands on its own lines: a heading demoted one level from
/// the guide's is refused as the section, a passing mention of the
/// heading words is refused too, and the body keeps the line right after
/// the heading, so an edit on the section's first body line is seen.
#[test]
fn the_section_is_found_at_its_own_heading_line_and_keeps_its_first_line() {
    let heading = guide_heading();
    let demoted = format!("intro text\n#{heading}\n\nsudo industry init\n");
    assert!(
        section_of(&demoted, &heading).is_none(),
        "a demoted heading was taken as the section"
    );
    let mention = "see ### Obeya from 2.0 for the steps\n";
    assert!(
        section_of(mention, &heading).is_none(),
        "a passing mention of the heading was taken as the section"
    );
    let guide = guide_section();
    assert!(
        guide.starts_with('\n'),
        "the section's first body line is no longer the blank line after the heading"
    );
    // The first body line is read: a wrong secret written on it is seen,
    // so a body that lost its first line hands over a red test.
    let edited = format!("INDUSTRY_OBEYA_KEYS\n{guide}");
    assert!(
        !gaps(&edited).is_empty(),
        "a wrong secret on the section's first body line was not seen"
    );
}
