# tehas plugins v1: what it asks of industry

Status: record, 2026-11-21. Nothing to build here yet.

The source is tehas `docs/specs/2026-11-21-plugins.md` and its parts
`-security`, `-web` and `-hooks`, at tehas commit `fbd436d8` (tehas pull
request #2643, open). The reference plugin is
tehas-app/tehas-plugin-floorplan. This page records what that spec asks of
industry. It is not a design.

## What a plugin is

A program from a git repository, pinned by commit, that adds a view to a
factory's dashboard and may report on a cycle's pull request. It runs on
the factory's host in a container of its own and gets only what a person
granted, for that commit.

## What industry does in v1

For a factory it manages, industry writes the plugin lines into the
`instance.env` it pushes:

```
TEHAS_PLUGIN=on
TEHAS_PLUGINS="floorplan=https://github.com/tehas-app/tehas-plugin-floorplan@<40-hex commit>"
TEHAS_PLUGIN_GRANTS_FLOORPLAN="<the same commit> view product model:2000000 action:refresh hook:after:change.offered"
TEHAS_PLUGIN_ACCESS=write
```

- `TEHAS_PLUGINS`: up to four `<name>=<url>@<commit>`.
- `TEHAS_PLUGIN_GRANTS_<NAME>`: the commit, then the grants. A grant for
  another commit grants nothing, and the plugin is refused.
- `TEHAS_PLUGIN_ACCESS`: the least permission on `TEHAS_REPO` that lets a
  person see a view. Required with `view` or `action:`.
- `TEHAS_PLUGIN_LIMITS` and `TEHAS_PLUGIN_MODEL_DAY` are optional.

The settings repository's pull request is the review. A new pin runs only
once both lines name the new commit and `tehas update` runs on the factory.
The factory checks the lines at load, as for any setting; industry keeps no
copy of the rules (`factory create` already asks the factory's own release).

## What industry reads

Two commands of the factory, run as the factory's user:

- `tehas plugin --json`: each plugin's pin, grants, state (`ready`,
  `building`, `refused`, `off`), refusal and last run. `{"api": 1, ...}`,
  with `api/plugin.schema.json` in tehas.
- `tehas plugin review <name> [<commit>] --json`: what a commit asks, what
  each ask lets it do, what changed since the pin, its base images, and the
  grants line to write.

With these industry can show where a plugin runs and why a factory refused
it. Nothing else is asked of industry.

## What there is not

- No adopt command and no ceiling. The first design had `tehas plugin
  adopt`, a `state/plugins.json` and a ceiling in `instance.env`. They were
  dropped: industry writes `instance.env` itself (`FACTORY_FILES` in
  `crates/settings/src/lib.rs`), so a ceiling in that file limits nothing.
- No secrets for plugins in v1.
- Nothing for the chats. Skills and tools for the chats are v2.

## When

The feature is building in tehas: the spec is a draft and nothing is built.
Nothing is due in industry until a tehas release ships it and industry takes
that release's files with `cargo xtask tehas pull`.

## v2

Plugins v2 is in tehas `docs/plans/2026-11-21-plugins-v2.md`, the handover,
which has a section on industry. Industry's part of v2 is written
separately, by its owner.

## Model endpoints (tehas 1.7.0)

A grant may name a provider, and an endpoint plugin adds providers that
industry registers for its factories. Industry's part is
`2026-11-23-plugin-endpoints.md`.
