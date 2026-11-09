# Cycle scoring rubrics

The rubrics the industrial engineer scores merged factory cycles against
(`docs/specs/2026-11-09-cycle-scoring.md`, "Rubrics"). One criterion a file.
`crates/rubrics` reads them; its crate documentation gives the format, and
the gate loads every file here, so a malformed one fails it.

Every `*.md` file here but this one is a rubric. Its header holds the name,
a one-line description, optional `traits` from the millwright's vocabulary
(`skills/millwright/traits/README.md`), the `pass` line and the labels with
their scores from 0 to 1. Its body has a `**Rubric**` section, what to
assess, and a `**Reason**` section, what the reason names.

Where two rubrics of the same name apply to a factory, the one whose traits
match more of the factory's words is used. Two with the same number refuse
the set.

`efficiency.md` and `verbosity.md` are adapted from Warp's skill-doctor
scorers, under the MIT licence in `LICENSE.warp`. Each keeps Warp's copyright
notice in its header.
