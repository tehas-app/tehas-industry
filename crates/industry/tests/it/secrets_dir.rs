//! Where industry's secrets are, as the binary reads them.

#[test]
fn secrets_dir_prefers_flag_then_credentials() {
    let creds = |v: &str| (v == "CREDENTIALS_DIRECTORY").then(|| "/run/credentials/x".to_owned());
    assert_eq!(
        industry::secrets_dir(Some(std::path::PathBuf::from("/flag")), creds),
        Some(std::path::PathBuf::from("/flag"))
    );
    assert_eq!(
        industry::secrets_dir(None, creds),
        Some(std::path::PathBuf::from("/run/credentials/x"))
    );
    assert_eq!(industry::secrets_dir(None, |_| None), None);
}
