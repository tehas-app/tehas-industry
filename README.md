# Industry (tehas-industry)

Industry (tehas-industry) owns several tehas factories, one per
project. Together they form an industry.

A tehas factory turns issues into reviewed pull requests for one
project. Industry runs many of them on one machine, each in an Incus
container of its own, and decides which project's work starts next.

What industry does:

- Creates, upgrades and drains factories. Each factory is a plain tehas
  install on a machine of its own.
- Shares the model servers between projects by priority, with a waiting
  limit so low-priority projects still get work done.
- Puts each project's dashboard at a name of its own on your tailnet.
  The dashboard has no sign-in.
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

`docs/upgrade-2.0.md` is the guide for moving a host from 1.0.x to 2.0:
the config check, the settings change, then the upgrade.

`deploy/README.md` says how to run industry on one machine.

## Building

These are designed and not built, or built and not yet deployed. They are
outside the contract and may change or go before the release that ships
them. `docs/contract.md`, "What is building", lists them all, among them:

- the Kubernetes backend, for more machines when there is more work: in the
  spec only (`docs/specs/2026-10-17-industry.md`, "Backends");
- spend limits beyond the token budgets;
- messages between factories;
- the merge queue (`docs/specs/2026-11-05-merge-queue.md`, a draft).

A host moves to 2.0 from 1.0.x only, as `docs/upgrade-2.0.md` says.

The design as a whole is `docs/specs/2026-10-17-industry.md`.

## Checking a change

`scripts/verify.sh` is the gate; its head comment says what it runs. Its
architecture test fails unless its time limit, `INDUSTRY_VERIFY_ARCH_SECONDS`,
is a whole number of seconds from 1 to 99999, written in ASCII digits, and the
standard's script prints its own heading as a whole line, so an emptied
script, or a limit such as `--help`, `0`, `infinity` or an empty one, never
reads ok.

## License

Apache-2.0. Copyright 2026 Jani Tarvainen, Trail Openers Oy.
See `LICENSE` and `NOTICE`.
