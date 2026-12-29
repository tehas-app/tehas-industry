//! The shared corpus: samples of each shape, and plain lines that must stay.
//! Public so every exit's test pushes the same list through, and a shape
//! added here is tested at each of them. Every value is made up, and a
//! token is joined to its prefix when asked, so no file holds one whole.

use crate::Shape;

/// A text that holds a secret: its shape, the whole text, and the value in
/// it that must not survive.
#[derive(Clone, Debug)]
pub struct Sample {
    pub shape: Shape,
    pub text: String,
    pub value: String,
}

impl Sample {
    /// Whether `text` still shows the value or its end. A value taken out but
    /// for its last letters counts as shown: those of a token are a part of
    /// its secret.
    pub fn shows_in(&self, text: &str) -> bool {
        let end = self.value.char_indices().rev().nth(ENDING - 1);
        text.contains(&self.value[end.map_or(0, |(i, _)| i)..])
    }
}

/// How many of a value's last characters are its end.
const ENDING: usize = 8;

fn sample(shape: Shape, text: String, value: &str) -> Sample {
    Sample {
        shape,
        value: value.to_owned(),
        text,
    }
}

/// A value standing alone, padded by words.
fn alone(shape: Shape, value: String) -> Sample {
    sample(shape, format!("found {value} in the log"), &value)
}

/// A made-up App's token with a JWT in it: `ghs_<app id>_` and three parts,
/// {"typ":"JWT","alg":"RS256"}, {"iss":"made-up"} and a signature as long as
/// a true one's.
fn app_token() -> String {
    format!(
        "ghs_1234567_eyJ{}.eyJ{}.{}",
        "0eXAiOiJKV1QiLCJhbGciOiJSUzI1NiJ9",
        "pc3MiOiJtYWRlLXVwIn0",
        "Made_Up-5ignature".repeat(20)
    )
}

/// Samples of every shape.
pub fn secret_samples() -> Vec<Sample> {
    let mut out = Vec::new();
    for p in crate::host_prefixes() {
        for tail in [
            "MadeUp0Tok3n".repeat(3),
            "x".repeat(16),
            format!("11MADEUP0_{}", "Fake9".repeat(12)),
        ] {
            out.push(alone(Shape::HostToken, format!("{p}{tail}")));
        }
    }
    // An App's token in its form of October 2026: the App's id and a JWT.
    let app = app_token();
    out.push(alone(Shape::HostToken, app.clone()));
    out.push(sample(Shape::HostToken, format!("(\"{app}\")."), &app));
    // Raw JSON: the token stands right behind the letter of a written escape.
    out.push(sample(
        Shape::HostToken,
        format!(r#"{{"said":"pushed with\n{app}\nand more"}}"#),
        &app,
    ));
    out.push(alone(
        Shape::GitlabToken,
        format!("glpat-{}", "fakeGL4b".repeat(3)),
    ));
    out.push(alone(Shape::SlackToken, format!("xoxb-{}", "1234-made-up")));
    out.push(alone(
        Shape::SlackToken,
        format!("xoxp-{}", "98765-not-real"),
    ));
    out.push(alone(
        Shape::ModelKey,
        format!("sk-{}", "madeupkey".repeat(4)),
    ));
    out.push(alone(
        Shape::ModelKey,
        format!("sk-proj-{}", "Not_A-Real1".repeat(3)),
    ));
    out.push(alone(
        Shape::AwsKeyId,
        format!("AKIA{}", "MADEUP0EXAMPLE00"),
    ));

    // Whole, cut short, and right behind the letter of a written escape.
    let read_key = format!("tehasr_0a1b2c3d_{}", "Made-Up_4ReadKey".repeat(3));
    let read_key = &read_key[..59];
    out.push(alone(Shape::ReadKey, read_key.to_owned()));
    out.push(alone(Shape::ReadKey, read_key[..24].to_owned()));
    out.push(sample(
        Shape::ReadKey,
        format!(r#"{{"said":"made\n{read_key}\nand more"}}"#),
        read_key,
    ));

    let body = "TWFkZVVwS2V5Qm9keU5vdEFSZWFsS2V5QXRBbGwwMDAw";
    for label in ["RSA PRIVATE KEY", "PRIVATE KEY", "OPENSSH PRIVATE KEY"] {
        out.push(sample(
            Shape::PrivateKey,
            format!("-----BEGIN {label}-----\n{body}\n{body}\n-----END {label}-----\n"),
            body,
        ));
    }
    out.push(sample(
        Shape::PrivateKey,
        format!("-----BEGIN EC PRIVATE KEY-----\n{body}\n{body}==\n(cut)"),
        body,
    ));
    out.push(sample(
        Shape::PrivateKey,
        format!(r#"-----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----\n"#),
        body,
    ));
    out.push(sample(
        Shape::PrivateKey,
        "-----BEGIN ENCRYPTED PRIVATE KEY-----".to_owned(),
        "BEGIN ENCRYPTED PRIVATE KEY",
    ));
    // PGP writes BLOCK after the words, at both ends: the label runs to the
    // hyphens that close it, so no ` BLOCK-----` may stand after a mask.
    out.push(sample(
        Shape::PrivateKey,
        format!(
            "-----BEGIN PGP PRIVATE KEY BLOCK-----\n{body}\n{body}\n-----END PGP PRIVATE KEY BLOCK-----\n"
        ),
        " BLOCK-----",
    ));
    // The old encrypted PEM: its two headers, a blank line, the body, and
    // no END line to stop at.
    out.push(sample(
        Shape::PrivateKey,
        format!(
            "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,0123456789ABCDEF0123456789ABCDEF\n\n{body}\n{body}\n(cut)"
        ),
        body,
    ));
    // A key body whose lines carry a log prefix: the body is still key text.
    out.push(sample(
        Shape::PrivateKey,
        format!(
            "-----BEGIN PRIVATE KEY-----\n2026-12-03 12:00:01 INFO {body}\n2026-12-03 12:00:02 INFO {body}\n(cut)"
        ),
        body,
    ));

    // {"alg":"HS256"}, {"sub":"made-up"} and a made-up signature.
    let jwt = format!(
        "eyJ{}.eyJ{}.{}",
        "hbGciOiJIUzI1NiJ9", "zdWIiOiJtYWRlLXVwIn0", "bWFkZS11cC1zaWduYXR1cmU"
    );
    out.push(alone(Shape::Jwt, jwt.clone()));
    out.push(sample(Shape::Jwt, format!("({jwt})."), &jwt));
    out.push(sample(
        Shape::Bearer,
        format!("sent Bearer {} upstream", "q1w2e3r4t5-fake"),
        "q1w2e3r4t5-fake",
    ));
    out.push(sample(
        Shape::Authorization,
        format!("Authorization: Basic {}", "bWFkZTp1cA=="),
        "bWFkZTp1cA==",
    ));
    out.push(sample(
        Shape::Authorization,
        format!(
            r#"curl -H "proxy-authorization: token {}" url"#,
            "not-real-at-all"
        ),
        "not-real-at-all",
    ));
    out.push(sample(
        Shape::UrlPassword,
        format!(
            "git clone https://someone:{}@example.org/o/r",
            "made-up-pass"
        ),
        "made-up-pass",
    ));
    for (text, value) in [
        ("GITHUB_TOKEN=abc123madeup", "abc123madeup"),
        (r#"{"client_secret": "s3cr3t-fake"}"#, "s3cr3t-fake"),
        ("--password hunter2-fake --verbose", "hunter2-fake"),
        ("export API_KEY='made up value'", "made up value"),
    ] {
        out.push(sample(Shape::NamedValue, text.to_owned(), value));
    }
    out
}

/// Lines that look a little like a secret and are not one.
pub fn plain_lines() -> Vec<String> {
    [
        "risk-free sk-short task-runner",
        "the bearer of news",
        "theghs_word and ghp_short",
        r"C:\new\ghp_short, C:\nghp_short and \nsk-short",
        r"100%nghp_short, a%3Dghp_short and \u001b[32mghp_short",
        r"one\nsk-ecdsa-sha2-nistp256@openssh.com AAAAmadeup someone@host",
        "ghs_short.example.com and theghs_word.txt",
        "sk-ssh-ed25519@openssh.com AAAAmadeup someone@host",
        "sk-ecdsa-sha2-nistp256@openssh.com AAAAmadeup someone@host",
        "git@github.com:o/r",
        "https://example.org/o/r and https://example.org/a:b",
        "max_tokens: 4096",
        "input_tokens=9000",
        "token_count: 12",
        "monkey: banana",
        "keyboard=us",
        "crate::key::Thing",
        "--token-file /run/f",
        "test result: ok. 12 passed",
        "a basic test",
        "AKIAshort xoxb-short glpat-short",
        "tehasr_0a1b2c3d, tehasr_0a1b2c3d_ and the prefix tehasr_ alone",
        "tehasr_status_of_the_factory",
        "-----BEGIN PUBLIC KEY-----",
        "-----BEGIN CERTIFICATE-----",
        "-----END PRIVATE KEY-----",
        "eyJ alone, a.b.c and eyJhbGciOiJIUzI1NiJ9.only-two",
        "see eyJabcdefgh.example.com now",
        "version 1.2.3.4",
    ]
    .map(str::to_owned)
    .to_vec()
}
