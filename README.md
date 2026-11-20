# tehas-industry

tehas-industry (industry for short) owns several tehas factories, one per
project. Together they form an industry.

A tehas factory turns GitHub issues into reviewed pull requests for one
project. Industry runs many of them on one machine, each in an Incus
container of its own, and decides which project's work starts next.

What industry does:

- Creates, upgrades and drains factories. Each factory is a plain tehas
  install on a machine of its own.
- Shares the model servers between projects by priority, with a waiting
  limit so low-priority projects still get work done, and all-hands for the
  one project that needs everything.
- Puts each project's dashboard at a name of its own, behind a GitHub login.
- Gives the factories one model gateway: it holds the real model tokens,
  counts token spend per project and holds each project to its daily and
  monthly token budget.
- Runs millwright: decides on parked issues and stale pull requests and
  answers safe planning questions, with precedent from every project.

tehas itself knows nothing of this. Industry drives each factory through
the factory API, the same commands a person types (`tehas status --json`,
`tehas limit`, `tehas drain`, `tehas export`), so a factory is as much at
home standing alone as in an industry. tehas still runs on its own with
`install.sh`.

## Who is who

- **Factory**: one per project, turns issues into pull requests.
- **Millwright**: the agent session that keeps one factory moving
  (`skills/millwright/SKILL.md`).
- **Workshop**: the long-running process the millwrights run in. It keeps a
  session on each factory and runs what they share: the watch, the pacer,
  shifts, the queue's sync, the App's token, the relay, the chat and the
  landing page.

The workshop is a place, not a boss. It directs nothing; the millwrights do
the work (`docs/plans/2026-11-07-workshop-rename.md`).

`docs/upgrade-1.0.md` is the checklist for moving a host from 0.37.x to
1.0, run while it still runs 0.37.x.

`deploy/README.md` says how to run industry on one machine. Its "Concierge"
section covers the optional customer service bot for visitors: its settings,
its secrets, the order to run it in and how to stop it.

## Building

These are designed and not built, or built and not yet deployed. They are
outside the 1.0 contract and may change or go before the release that ships
them (`docs/plans/2026-11-19-v1.0.0.md`, "Building features"):

- the Kubernetes backend, for more machines when there is more work: in the
  spec only (`docs/specs/2026-10-17-industry.md`, "Backends");
- spend limits beyond the token budgets;
- the industry MCP server (`docs/mcp.md`): built, and nothing deploys it yet;
- messages between factories;
- the merge queue (`docs/specs/2026-11-05-merge-queue.md`, a draft).

The design as a whole is `docs/specs/2026-10-17-industry.md`.

## License

Proprietary. Copyright (c) 2026 Jani Tarvainen. All rights reserved.
See `LICENSE`.
