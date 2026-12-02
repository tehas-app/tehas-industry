# The wizard's route snapshots

What the wizard's HTTP side answers for each route arm, as
`{status, headers, body}`, written by `crates/wizard/tests/it/routes.rs`.
Part of #2089, the route snapshots before the move to axum: the snapshots
say what is true today, so the move can be proven to keep it.

The body is kept as JSON where the answer is JSON, and as `{chars,
starts}` where it is text a browser takes (a script, a style, a page).
The headers kept are the ones that carry meaning: what the body is, how
long a client may keep it, what may load and frame it, and the no-sniff
mark `kit` puts on every answer.

A test fails when what it makes differs from the file here. When the
change is meant, write them again and read the diff:

```
UPDATE_WIZARD_SAMPLES=1 cargo test -p wizard --test it -- routes::
```
