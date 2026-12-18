//! A value that looks like a secret stops the load, in every file of the
//! settings repository that is committed: industry.toml and models.json at
//! the top, and a factory's factory.toml, instance.env, millwright.env,
//! models.json and settings.json. The refusal names the file, the key and
//! the shape, never the value. The samples are redact's made-up corpus.

use settings::load;

const INDUSTRY: &str = r#"
[adapter]
app_id = 1

[backend]
kind = "incus"
user = "tehas"
platform = "git@github.com:acme/tehas.git"

[pool.main]
ceiling = 4

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1
"#;

const FACTORY: &str = "tag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n";
const ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\n";
const MODELS: &str = r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#;

/// A settings repository with one good factory, `acme-web`.
struct Repo(testing::TestDir);

impl Repo {
    fn new() -> Repo {
        let r = Repo(testing::TestDir::new("industry-settings-values"));
        r.write("industry.toml", INDUSTRY);
        r.write("factories/acme-web/factory.toml", FACTORY);
        r.write("factories/acme-web/instance.env", ENV);
        r.write("factories/acme-web/models.json", MODELS);
        r
    }

    fn write(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn problems(&self) -> Vec<String> {
        load(&self.0).err().map(|p| p.0).unwrap_or_default()
    }
}

/// `s` as a TOML string.
fn toml_string(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
}

/// `s` in double quotes as the shell reads it.
fn shell_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// `s` as a JSON string.
fn json_string(s: &str) -> String {
    serde_json::Value::String(s.to_owned()).to_string()
}

/// Each place a value can stand: the file, the text that puts `value` there,
/// and the key the refusal names.
fn places(value: &str) -> Vec<(&'static str, String, &'static str)> {
    let provider = |v: &str| {
        format!(
            r#"{{"providers":{{"local":{{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN","name":{v}}}}}}}"#
        )
    };
    vec![
        (
            "industry.toml",
            INDUSTRY.replace(
                "user = \"tehas\"",
                &format!("user = \"tehas\"\nimage = {}", toml_string(value)),
            ),
            "backend.image",
        ),
        (
            "models.json",
            provider(&json_string(value)),
            "providers.local.name",
        ),
        (
            "factories/acme-web/factory.toml",
            FACTORY.replace("\"v0.8.0\"", &toml_string(value)),
            "tag",
        ),
        (
            "factories/acme-web/instance.env",
            format!("{ENV}NOTE={}\n", shell_string(value)),
            "NOTE",
        ),
        (
            "factories/acme-web/millwright.env",
            format!("MW_NOTE={}\n", shell_string(value)),
            "MW_NOTE",
        ),
        (
            "factories/acme-web/models.json",
            provider(&json_string(value)),
            "providers.local.name",
        ),
        (
            "factories/acme-web/settings.json",
            format!(r#"{{"theme":"dark","notes":[{}]}}"#, json_string(value)),
            "notes[0]",
        ),
    ]
}

#[test]
fn each_sample_as_a_value_is_refused_naming_its_key_and_shape() {
    for sample in redact::secret_samples() {
        for (file, text, key) in places(&sample.text) {
            let repo = Repo::new();
            repo.write(file, &text);
            let problems = repo.problems();
            let says = format!("{file}: {key} holds what looks like a secret");
            assert!(
                problems.iter().any(|p| p.starts_with(&says)),
                "{says:?} not in {problems:#?} for {:?}",
                sample.text
            );
            let shape = format!("({:?})", sample.shape);
            assert!(
                problems.iter().any(|p| p.contains(&shape)),
                "{shape} not in {problems:#?}"
            );
            assert!(
                problems.iter().all(|p| !p.contains(&sample.value)),
                "the value is printed in {problems:#?}"
            );
        }
    }
}

/// Each sample's value joined to a word before it, which the gate refuses:
/// the value, the joined text and the shape the gate gives. A token's
/// prefix inside a word with 20 or more after it counts for the gate, not
/// for the mask.
fn joined_samples() -> Vec<(String, String, redact::Shape)> {
    let mut out = Vec::new();
    for sample in redact::secret_samples() {
        for word in ["abc_", "x-", "Note9"] {
            let text = format!("{word}{}", sample.value);
            if let Some(shape) = redact::holds_secret(&text) {
                out.push((sample.value.clone(), text, shape));
            }
        }
    }
    out
}

#[test]
fn a_sample_joined_to_a_word_is_refused_as_the_gate_refuses_it() {
    let joined = joined_samples();
    // The shapes the gate reads inside a word each have a case that the
    // mask's find misses, so the test is not empty.
    let shapes = [
        redact::Shape::GithubToken,
        redact::Shape::GithubFineGrained,
        redact::Shape::ModelKey,
    ];
    for shape in shapes {
        assert!(
            joined
                .iter()
                .any(|(_, text, s)| *s == shape && redact::find(text).is_empty()),
            "no joined {shape:?} that find misses"
        );
    }
    for (value, text, shape) in joined {
        for (file, written, key) in places(&text) {
            let repo = Repo::new();
            repo.write(file, &written);
            let problems = repo.problems();
            let says = format!("{file}: {key} holds what looks like a secret ({shape:?})");
            assert!(
                problems.iter().any(|p| p.starts_with(&says)),
                "{says:?} not in {problems:#?} for {text:?}"
            );
            assert!(
                problems.iter().all(|p| !p.contains(&value)),
                "the value is printed in {problems:#?}"
            );
        }
    }
}

#[test]
fn a_joined_token_in_a_comment_or_unquoted_names_its_place() {
    for (value, text, shape) in joined_samples() {
        let cases = [
            (format!("NOTE={text}"), "NOTE"),
            (format!("A=1 # see {text}"), "line 3"),
            (format!("# NOTE={text}"), "line 3"),
        ];
        for (line, place) in cases {
            let repo = Repo::new();
            repo.write("factories/acme-web/instance.env", &format!("{ENV}{line}\n"));
            let problems = repo.problems();
            let says = format!(
                "factories/acme-web/instance.env: {place} holds what looks like a secret ({shape:?})"
            );
            assert!(
                problems.iter().any(|p| p.starts_with(&says)),
                "{says:?} not in {problems:#?} for {line:?}"
            );
            assert!(
                problems.iter().all(|p| !p.contains(&value)),
                "the value is printed in {problems:#?}"
            );
        }
    }
}

#[test]
fn a_short_tail_or_an_expansion_after_a_prefix_in_a_word_passes() {
    // Under 20 word characters after the prefix, or the rest read from
    // elsewhere when the file runs: the gate refuses neither.
    let short = format!("abc_{}{}", redact::GITHUB_PREFIXES[0], "x".repeat(19));
    let lines = [
        format!("NOTE={short}"),
        format!("NOTE=\"abc_{}${{TEHAS_X}}\"", redact::GITHUB_PREFIXES[0]),
        format!("NOTE=abc_{}$TEHAS_REST", redact::GITHUB_PREFIXES[3]),
        "NOTE=\"task-${TEHAS_NAME}\"".to_owned(),
    ];
    for line in lines {
        let repo = Repo::new();
        repo.write("factories/acme-web/instance.env", &format!("{ENV}{line}\n"));
        assert_eq!(repo.problems(), Vec::<String>::new(), "{line}");
    }
}

#[test]
fn plain_values_pass_the_check() {
    for line in redact::plain_lines() {
        for (file, text, _) in places(&line) {
            let repo = Repo::new();
            repo.write(file, &text);
            let problems = repo.problems();
            assert!(
                problems
                    .iter()
                    .all(|p| !p.contains("holds what looks like a secret")),
                "{line:?} in {file} refused: {problems:#?}"
            );
        }
    }
}

#[test]
fn ssh_public_keys_are_no_secret() {
    let key = "AAAAC3NzaC1lZDI1NTE5AAAAIExample/madeup+key0";
    let types = [
        "ssh-ed25519",
        "ssh-rsa",
        "ecdsa-sha2-nistp256",
        "ecdsa-sha2-nistp384",
        "ecdsa-sha2-nistp521",
        "sk-ssh-ed25519@openssh.com",
        "sk-ecdsa-sha2-nistp256@openssh.com",
    ];
    let keys: Vec<String> = types
        .iter()
        .map(|t| toml_string(&format!("{t} {key} millwright@teddy")))
        .collect();
    let repo = Repo::new();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[machine]\nssh_keys = [{}]\n", keys.join(", ")),
    );
    let s = load(&repo.0).unwrap_or_else(|p| panic!("{:#?}", p.0));
    assert_eq!(s.factories["acme-web"].machine.ssh_keys.len(), types.len());
}

#[test]
fn a_secret_name_is_refused_once_by_its_name() {
    let token = format!("{}{}", redact::GITHUB_PREFIXES[0], "MadeUp0Tok3n".repeat(3));
    let repo = Repo::new();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}GH_TOKEN={token}\n"),
    );
    let problems = repo.problems();
    assert_eq!(
        problems,
        [
            "factories/acme-web/instance.env: GH_TOKEN looks like a secret; secrets go in industry's secrets, never in the repository"
        ],
    );
}

/// A made-up GitHub token, joined so no file holds one whole.
fn token() -> String {
    format!("{}{}", redact::GITHUB_PREFIXES[0], "MadeUp0Tok3n".repeat(3))
}

#[test]
fn an_expansion_is_no_secret() {
    // Each line's secret is read from elsewhere when the file runs. In the
    // last, `$ss` is the whole word, and the shell expands it outside single
    // quotes.
    let lines = [
        "TEHAS_HEADER=\"Authorization: Bearer ${TEHAS_NAME}\"",
        "NOTE=\"apiKey: ${TEHAS_K}\"",
        "NOTE=\"--token ${TEHAS_T}\"",
        "NOTE=\"Bearer $TEHAS_X$TEHAS_Y\"",
        "NOTE=\"Authorization: token ${TEHAS_T}\"",
        "NOTE='--password $ss'",
    ];
    for line in lines {
        for file in ["instance.env", "millwright.env"] {
            let repo = Repo::new();
            let text = if file == "instance.env" {
                format!("{ENV}{line}\n")
            } else {
                format!("{line}\n")
            };
            repo.write(&format!("factories/acme-web/{file}"), &text);
            assert_eq!(repo.problems(), Vec::<String>::new(), "{file}: {line}");
        }
    }
}

#[test]
fn words_beside_an_expansion_that_look_secret_are_refused() {
    // Taken out, the expansion leaves a word that is no scheme: the file
    // holds it.
    let lines = [
        (
            "TEHAS_HEADER=\"Authorization: Bearer MadeUpBearerLettersOnly ${TEHAS_NAME}\"",
            "TEHAS_HEADER holds what looks like a secret (Authorization)",
            "MadeUpBearerLettersOnly",
        ),
        (
            "NOTE=\"password=MadeUpPassw0rd${TEHAS_X}\"",
            "NOTE holds what looks like a secret (NamedValue)",
            "MadeUpPassw0rd",
        ),
        (
            "NOTE=\"--password p\\$ss\"",
            "NOTE holds what looks like a secret (NamedValue)",
            "p$ss",
        ),
    ];
    for (line, says, value) in lines {
        let repo = Repo::new();
        repo.write("factories/acme-web/instance.env", &format!("{ENV}{line}\n"));
        let problems = repo.problems();
        assert_eq!(
            problems,
            [format!(
                "factories/acme-web/instance.env: {says}; secrets go in industry's secrets, never in the repository"
            )],
            "{line}"
        );
        assert!(problems.iter().all(|p| !p.contains(value)));
    }
}

/// The problems of `line` after [`ENV`] in instance.env, with the place
/// each must name, checked to name it and never print `secret`.
fn refused_at(line: &str, place: &str, secret: &str) {
    let repo = Repo::new();
    repo.write("factories/acme-web/instance.env", &format!("{ENV}{line}\n"));
    let problems = repo.problems();
    let says = format!("factories/acme-web/instance.env: {place} holds what looks like a secret");
    assert!(
        problems.iter().any(|p| p.starts_with(&says)),
        "{says:?} not in {problems:#?} for {line:?}"
    );
    assert!(
        problems.iter().all(|p| !p.contains(secret)),
        "the value is printed in {problems:#?}"
    );
}

#[test]
fn a_token_written_as_an_expansion_s_name_is_refused() {
    // A token is made of a variable's letters, so the form alone would pass
    // it as read from elsewhere.
    let token = token();
    for line in [
        format!("NOTE=\"Bearer ${token}\""),
        format!("NOTE='Bearer ${token}'"),
        format!("NOTE='apiKey: ${{{token}}}'"),
        format!("TEHAS_HEADER='Authorization: Bearer ${token}'"),
    ] {
        let name = &line[..line.find('=').unwrap()];
        refused_at(&line, name, &token);
    }
}

#[test]
fn a_token_given_as_an_expansion_s_default_is_refused() {
    let token = token();
    for op in [":-", ":=", ":+", ":?", "-", "="] {
        refused_at(&format!("NOTE=\"${{TEHAS_X{op}{token}}}\""), "NOTE", &token);
        refused_at(&format!("NOTE=${{TEHAS_X{op}{token}}}"), "NOTE", &token);
        refused_at(&format!("# NOTE=${{TEHAS_X{op}{token}}}"), "line 3", &token);
    }
}

#[test]
fn a_word_written_straight_after_an_expansion_counts() {
    refused_at(
        "NOTE=\"--password ${TEHAS_X}MadeUpPassw0rd\"",
        "NOTE",
        "MadeUpPassw0rd",
    );
    refused_at(
        "NOTE=\"apiKey: ${TEHAS_K}MadeUpKey0\"",
        "NOTE",
        "MadeUpKey0",
    );
    refused_at(
        "NOTE=\"--password ${TEHAS_X}${TEHAS_Y}MadeUpPassw0rd\"",
        "NOTE",
        "MadeUpPassw0rd",
    );
    refused_at(
        "NOTE=\"--password ${TEHAS_X}$TEHAS_Y-MadeUpPassw0rd\"",
        "NOTE",
        "MadeUpPassw0rd",
    );
}

#[test]
fn punctuation_straight_after_an_expansion_is_no_word_of_the_file() {
    // A credential word holds letters, digits and `_-.+=~`. What follows an
    // expansion past them, such as a URL's `@host` or a JSON value's closing
    // quote, is no part of the secret.
    let lines = [
        "TEHAS_URL=\"https://user:${TEHAS_PASS}@host\"",
        "TEHAS_URL=\"https://user:${TEHAS_PASS}@host/path\"",
        "NOTE='{\"apiKey\":\"${TEHAS_X}\"}'",
        "NOTE=\"Bearer ${TEHAS_X}\";",
        "NOTE=\"--password ${TEHAS_X}/path\"",
        "TEHAS_URL=\"https://user:${TEHAS_PASS}@db1.example.com:8080/v1/path\"",
        "TEHAS_URL=\"https://${TEHAS_USER}:${TEHAS_PASS}@localhost:5432/main_db\"",
    ];
    let mut refused = Vec::new();
    for line in lines {
        for file in ["instance.env", "millwright.env"] {
            let repo = Repo::new();
            let text = if file == "instance.env" {
                format!("{ENV}{line}\n")
            } else {
                format!("{line}\n")
            };
            repo.write(&format!("factories/acme-web/{file}"), &text);
            refused.extend(repo.problems().into_iter().map(|p| format!("{line}: {p}")));
        }
    }
    assert_eq!(refused, Vec::<String>::new());
}

#[test]
fn a_word_glued_after_punctuation_past_an_expansion_counts() {
    // A host, a port or a path word after `@`, `:` or `/` is an address's,
    // written in lower case. A word with a capital, or a long mix of letters
    // and digits, is the file's own, so the span counts.
    for line in [
        "NOTE=\"--password ${TEHAS_X}@MadeUpPassw0rd\"",
        "NOTE=\"--password ${TEHAS_X}:MadeUpPassw0rd\"",
        "NOTE=\"--password ${TEHAS_X}/MadeUpPassw0rd\"",
        "NOTE=\"--password ${TEHAS_X}@host/MadeUpPassw0rd\"",
        "NOTE=\"--password ${TEHAS_X}:madeuppassw0rd\"",
        "NOTE=\"--password $TEHAS_X@MadeUpPassw0rd\"",
        "NOTE=\"https://example.com --password ${TEHAS_X}@MadeUpPassw0rd\"",
    ] {
        let secret = line.rsplit(['@', ':', '/']).next().unwrap();
        refused_at(line, "NOTE", secret.trim_end_matches('"'));
    }
}

/// The problems of each of `lines`, written in a factory's `instance.env`
/// and in its `millwright.env`, each with its line.
fn problems_of_lines(lines: &[&str]) -> Vec<String> {
    let mut refused = Vec::new();
    for line in lines {
        for file in ["instance.env", "millwright.env"] {
            let repo = Repo::new();
            let text = if file == "instance.env" {
                format!("{ENV}{line}\n")
            } else {
                format!("{line}\n")
            };
            repo.write(&format!("factories/acme-web/{file}"), &text);
            refused.extend(repo.problems().into_iter().map(|p| format!("{line}: {p}")));
        }
    }
    refused
}

#[test]
fn a_url_s_host_port_and_path_after_its_userinfo_are_no_word_of_the_file() {
    // In `scheme://user:${X}@`, the `@` ends the userinfo, so what follows
    // is the URL's host, port and path, however they are written.
    let lines = [
        "TEHAS_URL=\"redis://:${TEHAS_PASS}@redis-01:6379/0\"",
        "TEHAS_URL=\"postgres://app:${TEHAS_PASS}@node01:5432/app\"",
        "TEHAS_URL=\"postgres://app:${TEHAS_PASS}@DB.example.com:5432/app\"",
        "TEHAS_URL=\"https://user:${TEHAS_PASS}@github.com/MyOrg/repo.git\"",
        "TEHAS_URL=\"https://${TEHAS_TOKEN}@github.com/MyOrg/repo.git\"",
    ];
    assert_eq!(problems_of_lines(&lines), Vec::<String>::new());
}

#[test]
fn a_word_with_short_runs_of_letters_and_digits_after_an_expansion_is_an_address_s() {
    // The mix of letters and digits is measured in each run of them, so a
    // host name such as `redis-01` is a part of an address.
    let lines = [
        "NOTE=\"--password ${TEHAS_X}/redis-01\"",
        "NOTE=\"--password ${TEHAS_X}@node-12:ab-1234\"",
    ];
    assert_eq!(problems_of_lines(&lines), Vec::<String>::new());
}

#[test]
fn a_long_mix_of_letters_and_digits_glued_after_an_expansion_counts() {
    // In lower case, a run of six or more letters and digits mixed, in a
    // word without a dot, is the file's own.
    for (line, secret) in [
        (
            "NOTE=\"--password ${TEHAS_X}:madeuppassw0rd\"",
            "madeuppassw0rd",
        ),
        (
            "NOTE=\"--password ${TEHAS_X}/made-uppassw0rd\"",
            "uppassw0rd",
        ),
        ("NOTE=\"--password ${TEHAS_X}@xk3j9q2m\"", "xk3j9q2m"),
    ] {
        refused_at(line, "NOTE", secret);
    }
}

#[test]
fn a_key_written_twice_in_json_is_checked_at_each_value() {
    // serde_json keeps a key's last value, and the file is committed as
    // written, so each value it was given is read.
    let token = token();
    let cases = [
        (
            "factories/acme-web/settings.json",
            format!(r#"{{"theme":"dark","note":"{token}","note":"x"}}"#),
            "note",
        ),
        (
            "factories/acme-web/settings.json",
            format!(r#"{{"notes":{{"a":["{token}"],"a":[]}}}}"#),
            "notes.a[0]",
        ),
        (
            "models.json",
            format!(
                r#"{{"providers":{{"local":{{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN","name":"{token}","name":"x"}}}}}}"#
            ),
            "providers.local.name",
        ),
        (
            "factories/acme-web/models.json",
            format!(r#"{{"x":{{"y":"{token}"}},"x":{{}},"providers":{{}}}}"#),
            "x.y",
        ),
    ];
    for (file, text, place) in cases {
        let repo = Repo::new();
        repo.write(file, &text);
        let problems = repo.problems();
        let says = format!(
            "{file}: {place} holds what looks like a secret (GithubToken); secrets go in industry's secrets, never in the repository"
        );
        assert!(
            problems.contains(&says),
            "{says:?} not in {problems:#?} for {text:?}"
        );
        assert!(
            problems.iter().all(|p| !p.contains(&token)),
            "the value is printed in {problems:#?}"
        );
    }
}

#[test]
fn a_commented_copy_of_a_variable_names_its_line() {
    // The comment's `NOTE=` is no assignment, though a real one has the
    // same value, so the line is named beside the variable.
    let token = token();
    let repo = Repo::new();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}NOTE={token}\nA=1 # NOTE={token}\n"),
    );
    let problems = repo.problems();
    let at = |place: &str| {
        format!(
            "factories/acme-web/instance.env: {place} holds what looks like a secret (GithubToken); secrets go in industry's secrets, never in the repository"
        )
    };
    assert_eq!(problems, [at("NOTE"), at("line 4")]);
}

#[test]
fn a_token_in_a_comment_or_after_a_secret_name_is_refused() {
    // secrets_in_env reads no comment and says a name, not a token beside
    // it, so each of these is the value check's to refuse.
    let token = token();
    let slack = format!("xoxb-{}", "1234-made-up");
    let cases = [
        (
            "instance.env",
            format!("{ENV}# GH_TOKEN={token}\n"),
            "line 3",
            "NamedValue",
        ),
        (
            "instance.env",
            format!("{ENV}# export TEHAS_SECRET=\"{slack}\"\n"),
            "line 3",
            "NamedValue",
        ),
        (
            "millwright.env",
            format!("#export GITHUB_TOKEN={token}\n"),
            "line 1",
            "NamedValue",
        ),
        (
            "instance.env",
            format!("{ENV}GH_TOKEN=$TEHAS_X # {token}\n"),
            "line 3",
            "GithubToken",
        ),
        (
            "instance.env",
            format!("{ENV}GH_TOKEN=\"$TEHAS_X\" {token}\n"),
            "line 3",
            "GithubToken",
        ),
    ];
    for (file, text, place, shape) in cases {
        let repo = Repo::new();
        repo.write(&format!("factories/acme-web/{file}"), &text);
        let problems = repo.problems();
        let says =
            format!("factories/acme-web/{file}: {place} holds what looks like a secret ({shape})");
        assert!(
            problems.iter().any(|p| p.starts_with(&says)),
            "{says:?} not in {problems:#?} for {text:?}"
        );
        assert!(
            problems
                .iter()
                .all(|p| !p.contains(&token) && !p.contains(&slack)),
            "the value is printed in {problems:#?}"
        );
    }
}

#[test]
fn the_variable_whose_value_holds_the_secret_is_named() {
    let token = token();
    let repo = Repo::new();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}A=1 NOTE={token}\n"),
    );
    assert_eq!(
        repo.problems(),
        [
            "factories/acme-web/instance.env: NOTE holds what looks like a secret (GithubToken); secrets go in industry's secrets, never in the repository"
        ],
    );
    // A name that looks secret is said by its name, once, and the other
    // variable on the line is not blamed.
    let repo = Repo::new();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}A=1 GH_TOKEN={token}\n"),
    );
    assert_eq!(
        repo.problems(),
        [
            "factories/acme-web/instance.env: GH_TOKEN looks like a secret; secrets go in industry's secrets, never in the repository"
        ],
    );
}

#[test]
fn a_key_that_looks_secret_is_refused_by_where_it_stands() {
    for sample in redact::secret_samples() {
        let key = json_string(&sample.text);
        let cases = [
            (
                "factories/acme-web/settings.json",
                format!(r#"{{"theme":"dark","notes":{{{key}:"x"}}}}"#),
                "a key in notes",
            ),
            (
                "factories/acme-web/settings.json",
                format!(r#"{{{key}:{{"inner":{key}}}}}"#),
                "a key at the top",
            ),
            (
                "models.json",
                format!(r#"{{"providers":{{{key}:{{}}}}}}"#),
                "a key in providers",
            ),
        ];
        for (file, text, place) in cases {
            let repo = Repo::new();
            repo.write(file, &text);
            let problems = repo.problems();
            let says = format!("{file}: {place} holds what looks like a secret");
            assert!(
                problems.iter().any(|p| p.starts_with(&says)),
                "{says:?} not in {problems:#?} for {:?}",
                sample.text
            );
            let shape = format!("({:?})", sample.shape);
            assert!(
                problems.iter().any(|p| p.contains(&shape)),
                "{shape} not in {problems:#?}"
            );
            assert!(
                problems.iter().all(|p| !p.contains(&sample.value)),
                "the value is printed in {problems:#?}"
            );
        }
    }
    // A TOML table named by a token.
    let token = token();
    let repo = Repo::new();
    repo.write("industry.toml", &format!("{INDUSTRY}\n[{token}]\nx = 1\n"));
    let problems = repo.problems();
    assert_eq!(
        problems,
        [
            "industry.toml: a key at the top holds what looks like a secret (GithubToken); secrets go in industry's secrets, never in the repository"
        ],
    );
}

#[test]
fn a_json_file_that_does_not_parse_is_refused_without_its_text() {
    // Industry's own models.json is read for its models only with a
    // [gateway], so without one only this check reads it.
    let token = token();
    for file in [
        "models.json",
        "factories/acme-web/models.json",
        "factories/acme-web/settings.json",
    ] {
        let repo = Repo::new();
        repo.write(file, &format!("{{\"note\": {token}\n"));
        let problems = repo.problems();
        assert!(
            problems.iter().any(|p| p.starts_with(&format!("{file}: "))),
            "{file}: {problems:#?}"
        );
        assert!(
            problems.iter().all(|p| !p.contains(&token)),
            "{file}: {problems:#?}"
        );
    }
}

#[test]
fn a_secret_outside_an_assignment_names_its_line() {
    let token = format!("{}{}", redact::GITHUB_PREFIXES[3], "MadeUp0Tok3n".repeat(3));
    let repo = Repo::new();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}# the old one was {token}\n"),
    );
    let problems = repo.problems();
    assert_eq!(
        problems,
        [
            "factories/acme-web/instance.env: line 3 holds what looks like a secret (GithubToken); secrets go in industry's secrets, never in the repository"
        ],
    );
}

#[test]
fn a_toml_file_that_does_not_parse_prints_no_secret() {
    let token = format!("{}{}", redact::GITHUB_PREFIXES[0], "MadeUp0Tok3n".repeat(3));
    for file in ["industry.toml", "factories/acme-web/factory.toml"] {
        let repo = Repo::new();
        repo.write(file, &format!("{FACTORY}note = {token}\n"));
        let problems = repo.problems();
        assert!(!problems.is_empty(), "{file}");
        assert!(
            problems.iter().all(|p| !p.contains(&token)),
            "{file}: {problems:#?}"
        );
    }
}
