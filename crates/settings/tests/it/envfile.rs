//! The secrets file's grammar (`settings::envfile`): what each line reads
//! as, that bash reads every taken line the same way, and that a refused
//! line is named by its number and never by its value.

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

use settings::envfile;

/// A value no message may hold.
const SECRET: &str = "s3cr3t-value";

/// Lines the grammar takes, with the name and value each sets.
const TAKEN: [(&str, &str, &str); 15] = [
    ("FOO=bar", "FOO", "bar"),
    ("export FOO=bar", "FOO", "bar"),
    ("export\tFOO=bar", "FOO", "bar"),
    ("  export \t FOO=bar", "FOO", "bar"),
    ("\tFOO=bar", "FOO", "bar"),
    ("FOO=bar # a comment", "FOO", "bar"),
    ("FOO=bar\t", "FOO", "bar"),
    ("FOO=", "FOO", ""),
    ("FOO='two words'", "FOO", "two words"),
    ("FOO=\"two words\"", "FOO", "two words"),
    ("FOO='a$b\\c`d\"e'", "FOO", "a$b\\c`d\"e"),
    ("FOO=app[bot]", "FOO", "app[bot]"),
    ("export FOO=app[bot]*?", "FOO", "app[bot]*?"),
    ("exportFOO=bar", "exportFOO", "bar"),
    ("_x1=a#b=c", "_x1", "a#b=c"),
];

#[test]
fn a_line_the_grammar_takes_reads_as_its_name_and_value() {
    for (line, name, value) in TAKEN {
        assert!(envfile::problems(line).is_empty(), "{line:?}");
        assert_eq!(
            envfile::parse(line),
            BTreeMap::from([(name.to_owned(), value.to_owned())]),
            "{line:?}"
        );
        assert_eq!(envfile::sets(line), Some(name), "{line:?}");
        assert_eq!(
            envfile::value_of(&format!("{line}\n"), name).as_deref(),
            Some(value),
            "{line:?}"
        );
    }
    for nothing in ["", "   ", "\t", "# a comment", "  # FOO=bar"] {
        assert!(envfile::problems(nothing).is_empty(), "{nothing:?}");
        assert!(envfile::parse(nothing).is_empty(), "{nothing:?}");
        assert_eq!(envfile::sets(nothing), None);
    }
}

/// The grammar is the part of the shell's that both read alike: bash, as a
/// factory's tehas sources its env, sets every taken line's name to the
/// value the reader gives.
#[test]
fn bash_reads_every_taken_line_as_the_reader_does() {
    for (line, name, value) in TAKEN {
        let mut bash = Command::new("bash")
            .arg("-c")
            .arg(format!(
                "set -a; . /dev/stdin; printf '%s' \"${{{name}-unset}}\""
            ))
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("bash runs");
        bash.stdin
            .take()
            .unwrap()
            .write_all(format!("{line}\n").as_bytes())
            .unwrap();
        let out = bash.wait_with_output().unwrap();
        assert!(out.status.success(), "{line:?}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), value, "{line:?}");
    }
}

/// Lines the shell reads otherwise than a plain reader would, or not as an
/// assignment at all. Each is refused, and the reason never holds the value.
#[test]
fn a_line_the_shell_reads_otherwise_is_refused() {
    let refused = [
        (format!("FOO ={SECRET}"), "a space before ="),
        (format!("FOO=two {SECRET}"), "more after the value"),
        (format!("FOO=\"a$b{SECRET}\""), "inside double quotes"),
        (format!("FOO='{SECRET}'y"), "more after the value"),
        (format!("FOO={SECRET}$(x)"), "reads specially"),
        (format!("FOO={SECRET};x"), "reads specially"),
        (format!("FOO=~/{SECRET}"), "reads specially"),
        (format!("export FOO={SECRET}{{a,b}}"), "reads specially"),
        (format!("FOO='{SECRET}"), "does not end"),
        (format!("FOO={SECRET}\r"), "carriage return"),
        (format!("FOO={SECRET}\u{1}"), "control character"),
        ("export FOO".to_owned(), "not NAME=value"),
        (SECRET.to_owned(), "not NAME=value"),
        (
            format!("INDUSTRY-GATEWAY-KEY-ACME={SECRET}"),
            "no variable name",
        ),
        (
            format!("INDUSTRY_MCP_KEY_ACME WEB={SECRET}"),
            "no variable name",
        ),
        (format!("1FOO={SECRET}"), "no variable name"),
        (format!("={SECRET}"), "no variable name"),
    ];
    for (line, says) in &refused {
        let why = envfile::problems(line);
        assert_eq!(why.len(), 1, "{line:?}: {why:?}");
        let why = &why[0];
        assert!(why.contains(says), "{line:?}: {why}");
        assert!(!why.contains(SECRET), "the value is never said: {why}");
    }
}

/// A value written by hand with no name may hold an `=`, and what stands
/// before it reads as a name: the line is told by its number, and nothing of
/// it is said (#3112).
#[test]
fn a_bare_value_with_an_equals_sign_is_told_by_its_number_alone() {
    let part = "c2VjcmV0LXZhbHVl";
    for line in [
        format!("{part}=x$y"),
        format!("{part}=x y"),
        format!("{part}='x"),
        format!("{part}=\"a$b\""),
        format!("export {part}=x;y"),
        format!("{part} =x"),
        format!("{part}+/{part}==$"),
        format!("{part}=x\r"),
    ] {
        let text = format!("A=1\n{line}\n");
        let e = envfile::checked("/s/industry.env", &text).unwrap_err();
        assert!(e.starts_with("/s/industry.env: line 2: "), "{e}");
        assert!(!e.contains(part), "a part of the value is said: {e}");
    }
}

#[test]
fn every_refused_line_is_listed_by_its_number() {
    let text = format!(
        "# industry's\nGOOD=1\nFOO ={SECRET}\n\nBAR=two {SECRET}\nexport\tOK=2\nnot a line\n"
    );
    let problems = envfile::problems(&text);
    assert_eq!(problems.len(), 3, "{problems:#?}");
    assert!(problems[0].starts_with("line 3: "), "{problems:#?}");
    assert!(
        problems[1].starts_with("line 5: more after the value"),
        "{problems:#?}"
    );
    assert!(problems[2].starts_with("line 7: "), "{problems:#?}");
    assert!(problems.iter().all(|p| !p.contains(SECRET)));

    let e = envfile::checked("/s/industry.env", &text).unwrap_err();
    assert_eq!(e.lines().count(), 3, "{e}");
    assert!(
        e.lines().all(|l| l.starts_with("/s/industry.env: line ")),
        "{e}"
    );
    assert_eq!(envfile::checked("x", "A=1\n"), Ok("A=1\n"));
    assert!(envfile::problems("").is_empty());
}

/// A file saved with Windows line ends is refused, not read with a carriage
/// return at the end of every value, which is what the shell would give.
#[test]
fn a_file_with_windows_line_ends_is_refused() {
    let problems = envfile::problems("A=1\r\nB=2\r\n");
    assert_eq!(problems.len(), 2, "{problems:#?}");
    assert!(problems[0].contains("Unix line ends"), "{problems:#?}");
}

/// The reader names a line the shell takes for an assignment even when the
/// grammar refuses its value, as a factory's instance.env may hold one; the
/// shell's rule for the name, not a line-wide one, so a tab after `export`
/// is seen (#1084) and a space before `=` is not an assignment.
#[test]
fn a_refused_line_is_still_named_as_the_shell_names_it() {
    assert_eq!(envfile::sets("export\tFOO=$HOME/x"), Some("FOO"));
    assert_eq!(
        envfile::value_of("TEHAS_WORK_REPO=$HOME/repos/web\n", "TEHAS_WORK_REPO").as_deref(),
        Some("$HOME/repos/web")
    );
    assert_eq!(envfile::sets("FOO =bar"), None);
    assert_eq!(envfile::sets("INDUSTRY-GATEWAY-KEY=K"), None);
}

/// What `refused_secrets` says of a file: every grammar problem and every
/// refused token, all at once, so a person fixes them in one pass.
#[test]
fn refused_secrets_lists_every_problem_not_the_first() {
    let text = format!("GH_TOKEN=t\nFOO ={SECRET}\nBAR=a {SECRET}\n");
    let refused = settings::refused_secrets(&text);
    assert_eq!(refused.len(), 3, "{refused:#?}");
    assert!(refused[0].starts_with("industry's secrets, line 2: "));
    assert!(refused[1].starts_with("industry's secrets, line 3: more after the value"));
    assert!(refused[2].starts_with("GH_TOKEN is refused"));
    assert!(refused.iter().all(|r| !r.contains(SECRET)));
    assert!(settings::refused_secrets("A=1\nexport B='x y'\n").is_empty());
}
