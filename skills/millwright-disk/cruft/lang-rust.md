# What a Rust project leaves

Read with `../SKILL.md`, for a factory with `lang=rust`.

## Cargo's target directory

- **Where:** `target/` at the root of every checkout, worktree and clone, and
  under any nested crate directory the workspace does not share.
- **Made by:** every build. Debug output, incremental data and test binaries
  add up: each worktree builds its own.
- **Size:** 3 to 7 GiB a checkout seen on a factory host.
- **Taken by:** whatever the platform's cleaner takes by name.
- **Do:** as the adapter's file says for build output.
- **Check first:** no build runs there. `cargo` makes it all again.
