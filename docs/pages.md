# Changing a page

The pages industry serves, with their scripts and styles, are written in the
Interface (<https://github.com/tehas-app/tehas-interface>). Industry takes its
crates by one tag in `Cargo.toml`, and converts its own types to what the
pages are drawn from in `crates/workshop/src/ui.rs`. So a page is changed
there, tried here, tagged there, and the pin is moved here.

## 1. Change it in the Interface

In a worktree of that repository, its `AGENTS.md` first. After a change of a
script or a style, run its `cargo xtask web`, or industry serves the new bytes
under the old name.

## 2. Try it here, before a tag exists

Put `.cargo/interface.toml` in your industry worktree, with the paths to your
Interface worktree, from the root of the industry one:

```toml
[patch."https://github.com/tehas-app/tehas-interface"]
tehas-interface-a2ui = { path = "../interface/crates/a2ui" }
tehas-interface-model = { path = "../interface/crates/model" }
tehas-interface-pages = { path = "../interface/crates/pages" }
tehas-interface-site = { path = "../interface/crates/site" }
```

`.cargo/config.toml` includes that file when it is there, so every cargo
command uses your files. The first one without `--locked` takes the four
sources out of `Cargo.lock`:

```sh
cargo metadata --format-version 1 > /dev/null
cargo test -p workshop --test it pages_frozen::     # each byte that changed
cd prototype/oracle && npm ci && npm run test:built # the pages at work
```

The frozen pages fail on a page you changed, and name the first place that
differs. Read that: it should be your change and no other. Leave the fixture
as it is until the pin moves.

Then take it out again:

```sh
rm .cargo/interface.toml && git checkout Cargo.lock
```

It cannot come along in a commit by accident. Git ignores the file.
`Cargo.lock` is the part that can be committed: without the file, `--locked`
refuses it, here and in CI, and with the file
`crates/xtask/tests/it/interface.rs` does. That test also refuses a `[patch]`
or a path in `Cargo.toml`, a branch or a commit in place of the tag, and two
tags.

## 3. Tag it

The Interface's `AGENTS.md`, "Releasing the Interface", says how and by whom.
A tag that industry pins is never moved or deleted.

## 4. Move the pin

Write the new tag on the four lines of `Cargo.toml`, then:

```sh
cargo metadata --format-version 1 > /dev/null       # moves Cargo.lock
git diff Cargo.lock                                 # the Interface's crates alone
cargo test -p workshop --test it pages_frozen::
```

Write the frozen pages again only for a change that was meant, as
`crates/workshop/tests/it/pages_frozen.rs` says, and read the diff of
`crates/workshop/tests/fixtures/pages-frozen.json`: it is what people will
see change. `cargo xtask quick` runs every test when the pin moved, the
frozen pages among them, and the workshop's when only `ui.rs` did.
