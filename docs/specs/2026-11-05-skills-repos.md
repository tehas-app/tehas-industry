# Skills from other repositories

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

Date: 2026-11-05. Status: approved, built (issue #436). "As built" at the end
says how the parts left to the builder were settled.

An industry can install skills from one or more git repositories of its
own choosing, beside the skills its release ships.

## Why

Today an industry's agents (the millwright in foreman, the concierge) run only
the skills in the release, under `/usr/local/share/industry/skills`
(`crates/industry/src/layout/mod.rs`, `host/layout.rs` when this was written), copied in by `industry host bootstrap`
and `industry host upgrade`. A team that has its own skills, for its stack or
its ways of working, has no place to put them short of a fork.

## What the owner asked for

"Make sure an industry can install custom skills repositories, one or more."
"Skill repos can be open or closed, e.g. https://github.com/trail-openers/mad-skillz"

## Settings

One `[[skills]]` table per repository in `industry.toml`:

```toml
[[skills]]
repo = "trail-openers/mad-skillz"   # owner/name on GitHub, any owner
ref = "3f2a…"                # a tag, or a full 40-character commit
path = "skills"              # optional: the directory in the repository
                             # that holds the skills; the root when unset
```

- `ref` must pin what is installed: a tag or a full commit. A branch name is
  refused, so the same settings install the same skills (AGENTS.md rule 2).
- The same `repo` twice is refused.
- A repository may be open (public) or closed (private), under any owner, not
  only tehas-app. A repository with no tags, as `trail-openers/mad-skillz` is
  today, is pinned by commit.
- Unset, the industry has the release's skills only, as today.

## Installing

- `industry host bootstrap` and `industry host upgrade` fetch each repository
  at its `ref` on the operator's machine, with `gh`, as they fetch the
  release. An open repository needs no access. A closed one works when the
  operator's own `gh` sign-in can read it; when it cannot, the install stops
  before the host changes and names the repository, never a token. No token
  goes to the host (rule 5), so a closed repository's skills reach the host
  only as the files copied in.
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

## As built

- The fetch is GitHub's `/repos/<repo>/tarball/<commit>`, read through
  `github-client` on the machine that runs the install. A ref that is not a
  full 40-character commit must be a tag: it is resolved with
  `/repos/<repo>/git/ref/tags/<ref>`, through
  an annotated tag to its commit. Load refuses a plain branch name (`main`,
  `master`, `trunk`, `develop`, `development`, `HEAD`, `refs/heads/...`), a
  short commit, and a ref that cannot be a tag; the install refuses any other
  name that is not a tag of the repository.
- `industry upgrade` runs on the host, as a person who signed in there, and
  fetches the release with industry's own GitHub token. It fetches the skills
  repositories the same way, with that token in a request's header, never in
  a command line. GitHub redirects the tarball to its storage, which gets no
  token. A closed repository works when that token can read it. When it
  cannot, the upgrade stops before the host changes, naming the repository
  and its ref and nothing GitHub answered.
- `industry bootstrap` runs before the host has its settings checkout, so it
  cannot know the `[[skills]]`. It installs the release's skills, as before.
  `init` says when the settings name skills repositories that are not in
  place, and the next `sudo industry upgrade` puts them there. An upgrade to
  the release in place goes ahead without `--force` when the skills
  repositories of the settings differ from the host's, so a change of `ref`
  needs no new release.
- Layout: each repository's skills go into the same skills directory as the
  release's, under their own names, so pi sees each by its own name. The
  checks run on the fetched copies and the release's unpacked `skills/`
  before any step that changes the host: a name clash, a repository or path
  with no skill, a skill name that is not a plain directory name, and a skill
  that holds a link or a special file each stop the upgrade. The copies are
  steps in the same list that puts the release's skills in place, after it,
  so `skills.prev` keeps the previous repositories' skills with the
  release's, and a rollback puts both back.
- Record: `skills/REPOS` beside `skills/COMMIT`, one line per repository:
  `<repo> <commit> <ref> <skill>...`. A line without a full commit is not
  read. `industry status` lists each repository with its commit, ref and
  skills. `industry workshop create` pushes the repositories' skills and the
  record into the workshop's container, clears the skills the container's own
  record names first, so a dropped skill does not stay, and counts them in
  what it has applied.
- A shift records `skill_repos`, a map of repository to commit, beside
  `skills` in `<state>/shifts/<factory>.jsonl`, and the workshop's database
  keeps the same in `shift_skill_repos`, one row per repository of a shift.
  `MW_SKILLS_COMMIT` is unchanged; `mw-mem` stamps only the release's commit.
- Read only: in the workshop's container the repositories' skills are root's
  and no one may write them, while the release's stay the millwright's. The
  evolving skills of `2026-11-01-skills-evolve.md` write only the release's
  skills and `learned/`, never a skill from another repository.
