# Dependency advisories

What the advisories check (`.github/workflows/advisories.yml`, set by
`deny.toml`) says about the crates in `Cargo.lock`, and what was decided
for each advisory it names. It is kept with the checks: a change that
clears an advisory, or meets a new one, updates this page with it.

## The rule for a release

A release may not pass the advisories check by silence. At the commit a
release tag names, the check is green, and every advisory it reports,
warning or ignored, has its row below with a reason. An advisory ignored
in `deny.toml` carries its id and its reason there, and the same row
here.

A vulnerable, unsound or yanked crate fails the check and has no row:
it is upgraded, or patched, before a release. An unmaintained crate only
warns. Each such warning is triaged here: upgraded away, patched, or
accepted with the reason it does not reach anything it could harm.

Run it locally, with cargo-deny at the version the workflow pins:

    cargo deny --locked check -W unmaintained advisories

## Advisories

Triaged 2026-12-03, against the RustSec database of that day. None is
ignored in `deny.toml`: each warns in every run, so it stays in sight.

| Advisory | Crate | Where it comes in | Decision | Reason | Look again |
| --- | --- | --- | --- | --- | --- |
| RUSTSEC-2026-0628 | calamine 0.38.0 | workshop, reading attached spreadsheets | Upgraded to 0.39.0 (#2315) | A denial of service on a crafted file; 0.39.0 is the fixed release. | Closed |
| Yanked | pin-project-lite 0.2.17 | tokio, hyper, axum and the async crates around them | Moved to 0.2.19 (#2315) | The index marks 0.2.17 yanked; 0.2.19 is a lockfile step in the same series. | Closed |
| RUSTSEC-2026-0374 | basic-toml 0.1.10 | askama_derive, through askama's `config` feature: site, wizard, workshop | Accepted, warns | Read at build time only, by the template macro, and only the repository's own `askama.toml` files. Nothing at run time and no outside input reaches it. The `config` feature stays: those files name site's HTML escape for every template. No askama release (0.16.1 is the newest) reads its config without it. | 2027-03-01, or at the next askama upgrade |
| RUSTSEC-2026-0543 | chrono 0.4.45 | a workspace dependency of the most crates, among them factory-api, wire, industry, provision and the workshop | Accepted, warns | Unmaintained with no known flaw, and no fixed release exists. Moving to jiff or time touches the time values most crates read, write and serialize, which is its own change with its own tests and contract read, not a dependency bump. | 2027-03-01 |
| RUSTSEC-2026-0192 | ttf-parser 0.25.1 | lopdf 0.42.0, from pdf-extract 0.12.1, from workshop | Accepted, warns | lopdf parses fonts with it only in `FontData::new`, when a PDF is written with an embedded font. pdf-extract only reads text out of a PDF and never calls it, so an attached PDF does not reach it. lopdf 0.44 makes it optional, but pdf-extract 0.12.1, the newest, asks for lopdf 0.42. | 2027-03-01, or at a pdf-extract release on a newer lopdf |
