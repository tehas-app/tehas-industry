# Handover, 2026-11-07: the ticket wizard after parts 1 to 6

For the owner, and for whoever builds part 8. Two things wait: a decision on
the wizard's memory, which part 8 needs, and the end-to-end repository's pull
request, which waits for a release.

Read with the spec, `docs/specs/2026-11-06-ticket-wizard.md`, and the plan,
`docs/plans/2026-11-06-ticket-wizard.md` (pull request #473, still open).

## Where things stand

- **On main (#520, merged 2026-11-07):** parts 1 to 6.
  - the `tehas panel` command in `factory-api`;
  - `[wizard]` and `[foreman] wizard` in settings;
  - foreman's frame sign-in and its `/wizard/` routes;
  - `may_withdraw` and `may_change` in `queue`;
  - the `wizard` crate with its binary `industry-wizard` and its page.
- **Off everywhere:** the wizard is off for every factory until
  `[foreman] wizard = true` and `[wizard]` are set. Nothing creates its
  container yet. That is part 8.
- **Keys:**
  - The wizard reads repositories as foreman's App, with
    `INDUSTRY_FOREMAN_APP_KEY`, and asks GitHub only for read-only tokens.
  - It calls the gateway with millwright's key, so `[wizard] pool` must be
    millwright's pool.
  - Its one new secret is `INDUSTRY_WIZARD_KEY`, which foreman uses to know a
    call comes from the wizard.
- **Not built:**
  - Part 7, the hand-off to the ticket page. It waits on #429.
  - Part 8: the host, `industry wizard create`, `tehas panel set` per factory,
    and the concierge's "Open the ticket wizard".
- **No release yet:** the newest tag, v0.13.1, is older than #520.

## 1. Decide whose `vipune` store the wizard reads (needed for part 8)

The wizard searches the team's memory before it proposes a ticket:

```
vipune --project <project> search <topic> --no-hybrid --recency 0.0 --limit 5 --no-touch --json
```

It only reads, never writes. When `vipune` is missing, or answers nothing
within 5 seconds, the search is empty and the wizard goes on with the code,
the docs and the issues. So any choice below works on the first day.

The spec left this open, and so did the millwright brainstorm spec
(`docs/specs/2026-11-02-millwright-brainstorm.md`, "Left open"). Today the
millwright's chat runs without `vipune` too.

The choices:

- **A. No memory at first.**
  - What it takes: install no `vipune` in the wizard's container.
  - The wizard: matches ideas with code, docs and issues only. It misses what
    the team decided in talk, such as "never show a 0-token row".
  - Cost: none now. This can change later without touching the wizard.
- **B. A read-only copy of the team's store.**
  - What it takes: people's brainstorm sessions write the team's store.
    Industry copies a snapshot of it (`vipune backup`) to the host on a
    schedule. The wizard's container gets it read-only, with
    `--db-path` pointing at it, and the `vipune` binary.
  - The wizard: sees what the team decided, by project.
  - Cost: a sync job, and a place the snapshot lives on the host.
  - Who sees what: the wizard searches only its own factory's project, and
    serves only people who can read that repository.
- **C. The millwright's own store.**
  - What it takes: give the millwright's chat `vipune` and its own store. The
    wizard reads that store read-only.
  - The wizard: sees only what the millwright decided, not people's sessions.
  - Cost: two steps, which needs the millwright's decision first.

What to check whichever you choose: does `vipune search --no-hybrid` need its
embedding model in the container? If it does, B and C carry that model as
well.

My recommendation: **A for the first factory, then B.** A needs nothing and
can't go wrong. B gives the wizard the one thing code and docs cannot, and it
reads the same store people already write. Part 8 can ship with A and add B
as its own pull request.

Tell the builder of part 8 the choice. With B, also say where the snapshot
comes from, and how often it is copied.

## 2. The end-to-end repository's pull request (with the next release)

AGENTS.md asks that a change to the public items of `factory-api`, or to the
`tehas` arguments it builds, gets its own pull request in the end-to-end
repository.

#520 changed both:

- **New public items:** `Panel`, `Panels`, `PanelSet`, `panel_clear` and
  `PANELS_MAX`.
- **New arguments:** `tehas panel show|set|clear`.
- **Unchanged:** every existing item and argument.

The end-to-end repository pins a tagged industry release, not a commit. Its
`manifest.toml` and `Cargo.toml` name the same tag, and a test checks that.
So its pull request can only come after a release that holds #520.

It is behind anyway: it names industry v0.8.9 and tehas v0.24.6, while
industry is at v0.13.1.

When the first release with #520 is tagged:

1. In the end-to-end repository, start a branch from main.
2. Set `[tehas-industry] tag` in `manifest.toml` and the `factory-api` tag in
   `Cargo.toml` to that release. Then run `cargo update -p factory-api`, so
   `Cargo.lock` holds its commit.
3. Set `[tehas] tag` to a signed tehas release of v0.25.0 or later, the first
   with `tehas panel`. Check that the release key in the manifest still
   verifies it.
4. Add a test beside `tests/allowance.rs`, as the limit test does for limits:
   - `panel set` with a label and an https URL;
   - `panel show --json` parsed with `Panels::parse`, which names that panel;
   - `panel clear`, then nothing shows.
5. Open the pull request. Its green run is the gate for adopting that tehas
   and that industry release, so adopt neither on a host before it is green.

Check after: the run on that pull request is green. If the panel test fails
and the limit test passes, the seam is in `factory-api`'s panel code or in
the fixture `crates/factory-api/tests/fixtures/tehas/panels.json` here.
Recopy the fixture from that tehas release and say so in its `SOURCE`.
