//! The names of industry's releases and their files, and Obeya's: where
//! each is released, and what a tag's files are called for an
//! architecture. The signatures and this program's own version are
//! `host::release`'s.

/// Where the releases are.
pub const REPO: &str = "tehas-app/tehas-industry";

/// `uname -m` as a release's architecture.
pub fn arch(uname_m: &str) -> Result<&'static str, String> {
    match uname_m.trim() {
        "x86_64" | "amd64" => Ok("x86_64"),
        "aarch64" | "arm64" => Ok("aarch64"),
        other => Err(format!("no release is built for {other}")),
    }
}

/// The tarball of a tag for an architecture.
pub fn tarball(tag: &str, arch: &str) -> String {
    format!("industry-{tag}-linux-{arch}.tar.gz")
}

/// The tarball, its hash and its signature.
pub fn files(tag: &str, arch: &str) -> [String; 3] {
    let t = tarball(tag, arch);
    [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")]
}

/// Where Obeya's releases are.
pub const OBEYA_REPO: &str = "tehas-app/tehas-obeya";

/// Obeya's program, the one file its tarball must hold.
pub const OBEYA_PROGRAM: &str = "tehas-obeya";

/// Obeya's tarball of a tag for an architecture.
pub fn obeya_tarball(tag: &str, arch: &str) -> String {
    format!("{OBEYA_PROGRAM}-{tag}-linux-{arch}.tar.gz")
}

/// Obeya's tarball, its hash and its signature.
pub fn obeya_files(tag: &str, arch: &str) -> [String; 3] {
    let t = obeya_tarball(tag, arch);
    [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")]
}
