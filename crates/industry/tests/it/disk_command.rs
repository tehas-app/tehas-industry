//! `industry disk guard` from the command line.

use provision::disk;

/// The binary takes only `--once`, and refuses malformed settings with 78
/// before it reads anything.
#[test]
fn the_command_takes_once_and_fails_closed() {
    let bin = env!("CARGO_BIN_EXE_industry");
    let dir = testing::TestDir::new("industry-disk-cli");
    let d = dir.display().to_string();
    let run = |args: &[&str]| {
        std::process::Command::new(bin)
            .args(args)
            .env_clear()
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(
        run(&["disk", "guard", "--repo", &d, "--state", &d]),
        Some(64)
    );
    assert_eq!(
        run(&["disk", "guard", "--once", "--repo", &d, "--state", &d]),
        Some(78)
    );
    assert!(!dir.join(disk::FINDING).exists());
}
