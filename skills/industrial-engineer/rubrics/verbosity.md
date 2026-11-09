---
# Adapted from Warp's skill-doctor scorer verbosity.md
# (warpdotdev/common-skills, .agents/skills/skill-doctor/scorers/ at 8792394).
# Copyright (c) 2026 Denver Technologies, Inc. MIT licence: see LICENSE.warp.
# Changed: a factory cycle has no user in the loop, so the recipient is the
# person who reviews the pull request; code comments are scored here, as the
# cycle scoring spec asks; the pass line is added.
name: Verbosity
description: "Whether the cycle's written output was proportionate to the work."
pass: 1
labels:
  - value: "proportionate"
    description: "The output matched the work: it said what changed and what needs review, no point was repeated or restated, and nothing the reviewer needed was left out."
    score: 1
  - value: "verbose"
    description: "The output was padded repeatedly: preamble restating the issue, summaries re-describing a visible diff, filler in place of plain statements, comments that repeat the code, or a pull request body whose length or template sections outstrip the diff it describes. The signal to noise ratio is poor."
    score: 0.2
  - value: "terse"
    description: "The output under-communicated: a pull request that does not say what changed or needs review, or information the reviewer needed to act left out."
    score: 0.1
---
**Rubric**

Evaluate the cycle's natural-language output to the people who review it:
the pull request's title and body, the comments in the code it changed, and
its messages on the issue. Not about diff size or log length. Judge from the
reviewer's side: someone who needs to know what changed, why, and what to
check. The bullets below are common patterns, not an exhaustive checklist.
Judge anything else that leaves the output out of proportion to the work.

Assess:

- **Proportionality.** Prose volume matched the complexity of the work.
  Judge the pull request body against the diff it describes, not against the
  rest of the cycle: a bloated body on top of otherwise tight messages is
  still `verbose`, not averaged into `proportionate` by the messages around
  it.
- **Padding.** Preamble restating the issue, closing summaries that
  re-describe a visible diff, or an optional or inapplicable template section
  kept only because the template listed it rather than because it says
  something this change adds. A section the project's template requires is
  exempt from that test, and answering it briefly is not padding, but an
  elaborate answer to a required section is. A multi-section body is not
  itself evidence of proportionality: judge what each section says, not
  whether the structure is filled in.
- **Code comments.** Comments that restate what the code says, narrate the
  change, or explain a why the code already makes plain.
- **Redundancy.** Re-explaining the same point across the body, the commits
  and the issue, or summarizing a summary.
- **Inflation.** Filler, hedging, and embellishment ("comprehensive",
  "robust") in place of a plain statement.
- **Under-communication.** A pull request that does not say what changed or
  needs review, or leaves out information the reviewer needed.

**Reason**

One to three sentences quoting one representative passage (a padded opener,
a redundant summary, a comment that repeats its code, a thin body) or, for
`proportionate`, what kept it tight.
