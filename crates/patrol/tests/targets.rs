//! Which repositories a patrol may scan: those in `[patrol] targets`, and
//! a factory's product only once its own setting allows it.

use patrol::targets;
use testing::TestDir;

const INDUSTRY: &str = r#"
[github]
app_id = 123456

[backend]
kind = "incus"
user = "tehas"

[pool.main]
ceiling = 4

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1
"#;

const FACTORY: &str = "tag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n";

const ENV: &str = "TEHAS_REPO=tehas/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
const MODELS: &str = r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#;

fn settings(industry: &str, factory: &str) -> settings::Settings {
    let d = TestDir::new("patrol-targets");
    std::fs::write(d.join("industry.toml"), industry).unwrap();
    let f = d.join("factories/tehas-web");
    std::fs::create_dir_all(&f).unwrap();
    std::fs::write(f.join("factory.toml"), factory).unwrap();
    std::fs::write(f.join("instance.env"), ENV).unwrap();
    std::fs::write(f.join("models.json"), MODELS).unwrap();
    settings::load(&d).unwrap()
}

const PATROL: &str = "\n[patrol]\ntargets = [\"tehas/tools\", \"tehas/web\"]\n";

#[test]
fn no_patrol_section_stops() {
    let s = settings(INDUSTRY, FACTORY);
    assert_eq!(
        targets::patrol(&s).unwrap_err(),
        "no [patrol] in industry.toml"
    );
    assert_eq!(
        targets::check(&s, "tehas/tools").unwrap_err(),
        "no [patrol] in industry.toml"
    );
}

#[test]
fn an_unknown_target_is_refused() {
    let s = settings(&format!("{INDUSTRY}{PATROL}"), FACTORY);
    assert!(targets::check(&s, "tehas/tools").is_ok());
    let why = targets::check(&s, "tehas/other").unwrap_err();
    assert_eq!(
        why,
        "tehas/other is not in [patrol] targets in industry.toml"
    );
    assert!(
        targets::check(&s, "TEHAS/TOOLS").is_err(),
        "names match exactly"
    );
}

/// tehas/web is factory tehas-web's TEHAS_REPO: listed, it is still
/// refused until that factory says `product = true`.
#[test]
fn a_product_is_refused_by_default() {
    let s = settings(&format!("{INDUSTRY}{PATROL}"), FACTORY);
    let why = targets::check(&s, "tehas/web").unwrap_err();
    assert!(why.contains("factory tehas-web's product"), "{why}");
    assert!(why.contains("[patrol] product = true"), "{why}");

    let s = settings(
        &format!("{INDUSTRY}{PATROL}"),
        &format!("{FACTORY}\n[patrol]\nproduct = false\n"),
    );
    assert!(targets::check(&s, "tehas/web").is_err());

    let s = settings(
        &format!("{INDUSTRY}{PATROL}"),
        &format!("{FACTORY}\n[patrol]\nproduct = true\n"),
    );
    assert!(targets::check(&s, "tehas/web").is_ok());
}
