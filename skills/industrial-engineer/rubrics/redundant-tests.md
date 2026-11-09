---
name: Redundant tests
description: "Whether the cycle wrote the tests the project asks for, and no more."
pass: 0.8
labels:
  - value: "as_asked"
    description: "Every test the cycle added or changed checks behaviour the project's guidance asks to be tested, and no case is checked twice."
    score: 1
  - value: "some_redundant"
    description: "One or two tests go beyond what the project asks for, such as a case already covered, with no weight on the suite."
    score: 0.8
  - value: "mostly_redundant"
    description: "Several tests go beyond what the project asks for: repeated cases, tests of the language, a library or a constant."
    score: 0.4
  - value: "dominated"
    description: "Redundant tests make up most of what the cycle added, so the suite grew far past the change it checks."
    score: 0.2
---
**Rubric**

Evaluate the tests the cycle added or changed in its pull request against
what the project's own guidance asks for: its `AGENTS.md`, its contributing
notes, and the conventions its existing tests follow. The standard is the
project's, not a general idea of good coverage. A test the guidance asks for
is never redundant, however small.

Assess:

- **The same case twice.** Two tests that set up the same state and check
  the same outcome, or a test that repeats one already in the suite.
- **Tests of the language or a library.** A test whose failure could only
  mean the compiler, the standard library or a dependency is broken.
- **Tests of a constant.** A test that only checks a value equals what the
  code sets it to.
- **Weight.** Redundant tests that slow the gate or make a later change touch
  many tests count for more than a cheap extra case.

**Reason**

One to three sentences: the dominant fault with a rough count (three tests
of the same case, two tests of a constant), and the cause a person could fix:
a skill, an instruction, a setting.
