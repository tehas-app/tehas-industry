# Asks from tehas-industry to tehas-yokoten, drafts, 2026-11-17

Not filed yet. Consumer spec: `docs/specs/2026-11-17-yokoten-knowledge.md`.
Tracked by tehas-app/tehas-industry#1396.

## Issue: context_get by scope and search words alone

`context_get` (dev-loop spec, section 5.1) requires one of `issue` and `pr`.
Two readers in tehas-industry have neither:

- The ticket wizard, while a person shapes a ticket that is not filed yet.
- The millwright chat, for a question about a whole factory.

Ask: accept a read with `scope` and `q` and no `issue` or `pr`. It would
return step 2 (the guards of active incidents) and step 3 (learnings of the
repository and its project, `q` matches first), and skip step 1. The stamp of
the read carries no pointer.

## Comment on tehas-yokoten#16 (and the bridge spec's question 1)

A third source for the bridge: the millwright's memory. The owner decided on
2026-11-17 that everything it holds goes to yokoten, per project, in a daily
batch: lessons, cases with outcomes, outcome counts per signal, answered asks,
triage verdicts, observations. Not holds.

tehas-industry would give the bridge an export, as tehas does
(`tehas memory export`, tehas#2375): `industry-millwright mem export --jsonl
[--since <id>]`, numbered schema 1, every row with its scope (factory,
industry, global, trait), industry and factory. The bridge would scrub,
generalise, map and send as it does for vipune, so that code lives once.

Mapping: a factory row goes to that factory's project. Industry, global and
trait rows go to one home project and are shared across the tenant with the
share press of the horizontal expansion spec (S5). In one memory today, 38 of
86 lessons are factory scope; the rest are wider.

If the bridge cannot take a third source, industry builds the same steps
itself (`industry-millwright mem share`).
