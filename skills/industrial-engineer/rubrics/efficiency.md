---
# Adapted from Warp's skill-doctor scorer efficiency.md
# (warpdotdev/common-skills, .agents/skills/skill-doctor/scorers/ at 8792394).
# Copyright (c) 2026 Denver Technologies, Inc. MIT licence: see LICENSE.warp.
# Changed: a factory cycle has no user in the loop, so the cost to a person is
# the review rounds and comments they had to write; the pass line is added.
name: Efficiency
description: "Whether the cycle worked directly toward its result, or wasted effort on redundant steps, avoidable rework, or review rounds."
pass: 0.8
labels:
  - value: "highly_efficient"
    description: "The cycle took a direct path: nothing re-read or re-run, independent steps batched, no work redone."
    score: 1
  - value: "mostly_efficient"
    description: "The cycle slipped once or twice: a duplicated read, an early retry, or a small correction, with no knock-on cost."
    score: 0.8
  - value: "mostly_inefficient"
    description: "The cycle wasted effort repeatedly, or caused a round of rework an earlier check would have prevented."
    score: 0.4
  - value: "highly_inefficient"
    description: "Waste dominated the cycle: the same defect reworked across steps, repeated review rounds on the same point, or extended flailing or looping."
    score: 0.2
---
**Rubric**

You are scoring one merged factory cycle: its steps and their evidence, the
parts of its log this rubric asks for, and its pull request with the review
comments on it. Evaluate the full cost of reaching the result: the steps the
cycle took, the rework it caused, and the attention it took from the people
who reviewed it. Score against what a competent engineer with the same tools
would have needed, not against what was achievable with only what the cycle
happened to have. A mistake that looks unavoidable in context still counts if
better tooling, a skill, or a check would have prevented it: name that cause
in the reason. The bullets below are common sources of waste, not an
exhaustive checklist. Judge any other way the cycle cost more than it should
have.

Assess:

- **Rework from mistakes.** Work redone because the cycle got it wrong the
  first time: a test or build failure a local check would have caught, edits
  to the wrong file, a misread requirement later reverted.
- **Cost to reviewers.** Review rounds and comments a person had to write are
  the most expensive waste. A question settled before building is cheap; the
  same point raised in review after building the wrong thing is not.
- **Information gathering.** Re-reading, re-running, or re-searching for
  something already found; reading a large file end to end when a targeted
  search would answer it.
- **Routine-step overhead.** A roundabout way of doing something that is a
  standard, repeated part of the factory's work, with more steps, more calls,
  or a broader operation than the step needs, when a more direct path was
  available. Weight this beyond its one-cycle cost: the same avoidable
  overhead recurs on every future cycle until a skill or rule fixes the
  pattern.
- **Batching.** Independent reads, searches, or workstreams run one after
  another across turns instead of together.
- **Flailing.** Retrying a failing approach unchanged, or guessing when
  reading the code or docs would have settled it. An abandoned path only
  counts against the cycle when the information to avoid it was already
  available.
- **Tool calls.** The `tools` part gives the cycle's tool calls and how many
  failed, and each role's line its own. Many failed calls, or many calls for
  a small change, point to flailing or a roundabout routine step: find where
  in the steps or the log, and cite that. The counts alone are not evidence
  of waste. When the part says the counts were not recorded, judge from the
  steps and the log alone and do not guess them.
- **Verification timing.** Checks run once, early enough to catch a defect
  before the pull request was opened, not deferred until review or re-run
  redundantly.

**Reason**

One to three sentences naming the dominant source of waste with a rough count
(three fix-test rounds, four redundant reads, two review rounds on the same
point), and the likely fixable cause: a missing or weak skill, an ambiguous
instruction, a late check, a setting. When a skill exists that should have
prevented the waste, name the skill.
