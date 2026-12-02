# A2UI v1.0 protocol schemas, copied

The A2UI v1.0 JSON Schema documents of the `specification/v1_0/json/`
folder, copied unchanged. Nothing is fetched at runtime: the reader and
the edge check of this lane will read these files (issue #2099, the UI
layer spec §7.3). `MANIFEST` holds the sha256 of every file here, which
the gate checks, as the vendored rule does for `vendor/tehas`.
`sample.json` is upstream's own sample document, kept so the folder
matches upstream; the streams of `crates/xtask/tests/it/a2ui.rs` are
this repository's fixtures.

    upstream: https://github.com/a2ui-project/a2ui
    commit:   9319cedd44ba9b0739afc5d2cf65460c9abe63b4
    version:  v1.0 (specification/v1_0/json/)
    licence:  Apache-2.0 (LICENSE beside these files)
    fetched:  2026-12-02

A move to a new major version is a decision of its own: it replaces the
whole folder and the pin above in one pull request. The files keep their
upstream names because they `$ref` each other by name.

`chat-catalog.schema.json` sits in `api/`, above this folder: the
industry's own catalog, the vocabulary the shell draws.
