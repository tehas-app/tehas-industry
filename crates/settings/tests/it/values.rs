//! A value that looks like a secret stops the load, in every file of the
//! settings repository that is committed: industry.toml and models.json at
//! the top, and a factory's factory.toml, instance.env, millwright.env,
//! models.json and settings.json. The refusal names the file, the key and
//! the shape, never the value. The samples are redact's made-up corpus.

use settings::load;

const INDUSTRY: &str = r#"
[github]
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

#[test]
fn an_expansion_is_no_secret() {
    let repo = Repo::new();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_HEADER=\"Authorization: Bearer ${{TEHAS_NAME}}\"\n"),
    );
    assert_eq!(repo.problems(), Vec::<String>::new());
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
