# A2UI v1.0 conformance cases, copied

The case files of the A2UI v1.0 test suite, copied unchanged: the ten
`agent_to_renderer` suites with their `valid` and `invalid` cases, the
`contact_form_example.jsonl` stream, the `testing_catalog.json` a
dynamic-value suite names in its own `catalog` field, and the basic
catalog (`catalogs/basic/v1/catalog.json`) under the name
`catalog.basic.json`. `LICENSE` is upstream's, beside these files.

The harness `crates/a2ui/tests/it/conformance.rs` runs every case
through the reader: a `valid` case must parse and apply, and every
`invalid` case must be refused. The catalog of a suite comes from the
suite file's own `catalog` field, not from the data, as upstream's
`run_tests.py` does.

Never edit a file here by hand: a case that reads as refused for the
wrong reason is a reader bug, not a case to bend.

    upstream: https://github.com/a2ui-project/a2ui
    commit:   9319cedd44ba9b0739afc5d2cf65460c9abe63b4
    version:  v1.0 (specification/v1_0/test/cases/)
    licence:  Apache-2.0 (LICENSE beside these files)
    fetched:  2026-12-02
