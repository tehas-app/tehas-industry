//! A host of 2.2 goes to this release through 2.3, and is told by which tag:
//! the first of that line in the changelog, which the pull request that opens a
//! release writes there and a merge of that line brings along.

const FILE: &str = "../../CHANGELOG.md";

fn main() {
    println!("cargo:rerun-if-changed={FILE}");
    let text = std::fs::read_to_string(FILE).unwrap_or_else(|e| panic!("{FILE}: {e}"));
    let tag = text
        .lines()
        .filter_map(|line| line.strip_prefix("## ")?.split(' ').next())
        .find(|tag| tag.starts_with("v2.3."))
        .unwrap_or_else(|| panic!("{FILE} names no release of 2.3"));
    println!("cargo:rustc-env=INDUSTRY_LAST_2_3={tag}");
}
