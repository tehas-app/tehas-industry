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
tehas-interface-auth = { path = "../interface/crates/auth" }
tehas-interface-inside = { path = "../interface/crates/inside" }
tehas-interface-model = { path = "../interface/crates/model" }
tehas-interface-pages = { path = "../interface/crates/pages" }
tehas-interface-program = { path = "../interface/crates/program" }
tehas-interface-site = { path = "../interface/crates/site" }
```

`.cargo/config.toml` includes that file when it is there, so every cargo
command uses your files. The first one without `--locked` takes the
Interface's sources out of `Cargo.lock`:

```sh
cargo metadata --format-version 1 > /dev/null
cargo test -p workshop --test it pages_frozen::     # each byte that changed
```

The frozen parts fail on a part of the ticket's page or a piece of Markdown that
you changed, and name the first place that differs. Read that: it should be your
change and no other. Leave the fixture as it is until the pin moves. The pages
themselves and the served files are frozen in the Interface.

The pages at work are tried in the Interface, which holds their prototype and
its scenarios. In your worktree of it:

```sh
cd prototype/oracle && npm ci && npm run test:both  # the prototype and the pages
```

Then take the patch out of industry again:

```sh
rm .cargo/interface.toml && git checkout Cargo.lock
```

It cannot come along in a commit by accident. Git ignores the file.
`Cargo.lock` is the part that can be committed: without the file, `--locked`
refuses it, here and in CI, and with the file
`crates/xtask/tests/it/interface.rs` does. Those tests also refuse:

- a `[patch]` or a path in `Cargo.toml`, a branch or a commit in place of the
  tag, two tags, and two commits;
- a build with an Interface crate that is not cargo's own checkout of the
  pin, as `cargo metadata` says, such as a `paths` in `.cargo/interface.toml`
  or in a parent folder's `.cargo/config.toml`, which leaves `Cargo.lock` as
  it was;
- a commit in `Cargo.lock` that is not the tag's, as
  `cargo update --precise` writes.

The last needs the tag in cargo's copy of the repository. A `--locked` build
in an empty `CARGO_HOME` fetches the commit alone: the test then says
`SKIPPED the Interface's pin` and how to fetch the tag, and passes, unless
`INDUSTRY_TEST_PIN` is set. They do not see an edit made by hand inside
cargo's checkout, or a `paths` given on one command's line with `--config`,
but for the pages' crate.

## 3. Tag it

The Interface's `AGENTS.md`, "Releasing the Interface", says how and by whom.
A tag that industry pins is never moved or deleted.

## 4. Move the pin

Write the new tag on every line of `Cargo.toml` that names the Interface,
then:

```sh
cargo metadata --format-version 1 > /dev/null       # moves Cargo.lock
git diff Cargo.lock                                 # the Interface's crates alone
cargo test -p workshop --test it pages_frozen::
```

Write the frozen parts again only for a change that was meant, as
`crates/workshop/tests/it/pages_frozen.rs` says, and read the diff of
`crates/workshop/tests/fixtures/pages-frozen.json`: it is what people will
see change. `cargo xtask quick` runs every test when the pin moved, the
frozen parts among them, and the workshop's when only `ui.rs` did.
