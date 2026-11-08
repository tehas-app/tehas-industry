# tehas-industry

tehas-industry (industry for short) owns several tehas factories, one per
project. Together they form an industry.

A tehas factory turns GitHub issues into reviewed pull requests for one
project. Industry runs many of them, on one machine or on a Kubernetes
cluster, and decides which project's work starts next.

What industry does:

- Creates, upgrades and drains factories. Each factory is a plain tehas
  install on a machine of its own.
- Shares the model servers between projects by priority, with a waiting
  limit so low-priority projects still get work done, and all-hands for the
  one project that needs everything.
- Puts each project's dashboard at a name of its own, behind a GitHub login.
- Gives the factories one model gateway: it holds the real model tokens,
  counts token spend per project and, later, limits it.
- Runs millwright: decides on parked issues and stale pull requests and
  answers safe planning questions, with precedent from every project.
- Scales: more machines when there is more work.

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

`deploy/README.md` says how to run industry on one machine. Its "Concierge"
section covers the optional customer service bot for visitors: its settings,
its secrets, the order to run it in and how to stop it.

Status: design. See `docs/specs/2026-10-17-industry.md`.

## License

Proprietary. Copyright (c) 2026 Jani Tarvainen. All rights reserved.
See `LICENSE`.
