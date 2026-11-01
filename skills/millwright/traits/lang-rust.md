# lang=rust

- On a takeover, run the workspace's clippy and format check yourself: a partial gate may run neither. Format only the changed files, never `--all`: it reformats other crates and conflicts open pull requests.
- A test binary that runs a sibling binary needs it built: `cargo metadata` shows no such link, so a gate that picks crates must declare it.
- In a fresh container the cargo registry starts empty. A gate that builds with `--offline` fails when the lock moves past the image: fetch the locked crates once.
