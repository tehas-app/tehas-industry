# Skills from other repositories

Date: 2026-11-05. Status: draft for the owner. Nothing here is built.

An industry can install skills from one or more git repositories of its
own choosing, beside the skills its release ships.

## Why

Today an industry's agents (the millwright in foreman, the concierge) run only
the skills in the release, under `/usr/local/share/industry/skills`
(`crates/industry/src/host/layout.rs`), copied in by `industry host bootstrap`
and `industry host upgrade`. A team that has its own skills, for its stack or
its ways of working, has no place to put them short of a fork.

## What the owner asked for

"Make sure an industry can install custom skills repositories, one or more."

## Settings

One `[[skills]]` table per repository in `industry.toml`:

```toml
[[skills]]
repo = "acme/agent-skills"   # owner/name on GitHub
ref = "v1.4.0"               # a tag, or a full 40-character commit
path = "skills"              # optional: the directory in the repository
                             # that holds the skills; the root when unset
```

- `ref` must pin what is installed: a tag or a full commit. A branch name is
  refused, so the same settings install the same skills (AGENTS.md rule 2).
- The same `repo` twice is refused.
- Unset, the industry has the release's skills only, as today.

## Installing

- `industry host bootstrap` and `industry host upgrade` fetch each repository
  at its `ref` on the operator's machine, with `gh`, as they fetch the
  release. A private repository works with the operator's own `gh` sign-in,
  and no token goes to the host (rule 5).
- Each skill (a directory with a `SKILL.md`) is copied in beside the release's
  skills. A skill whose name is a release skill's, or another repository's, is
  refused, and the install stops before anything on the host changes: no
  skill quietly wins over another.
- An upgrade replaces the skills of every repository, as it replaces the
  release's, so a skill dropped from a repository does not stay.
- A change of `ref` takes effect on the next `industry host upgrade`, which
  says which repositories and commits it put in place.

## Who runs them

Industry's own agents: foreman's millwright sessions and the concierge, which
load every skill in the skills directory. A factory's own agents are tehas's:
a project's skills live in its `.agents/skills/` (tehas `host/docs/features.md`),
and a factory that should install skills from other repositories is a proposal
in the tehas repository (AGENTS.md rule 1).

## Records

- `industry status` lists each repository with the commit installed.
- A shift records the commit of each skills repository it ran, beside
  `MW_SKILLS_COMMIT`, so the stats of `2026-11-01-skills-evolve.md` can tell
  which skills a shift had.
- Skills from another repository are read only to industry: the evolving
  skills of `2026-11-01-skills-evolve.md` never write to them.

## Left to the builder

- The fetch: `gh api repos/<repo>/tarball/<ref>` or a shallow clone.
- The layout under the skills directory, as long as each skill's name stays
  the name pi sees.
