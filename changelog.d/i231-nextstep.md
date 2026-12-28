### Changes

- Words that a factory, its machine or a container wrote stand in quotes in a message, named as theirs, and the next step that a message names is industry's own.

### Adopter action

- If a monitor or a script of yours matches lines of industry's log, alerts or messages: the words of a factory, its machine or a container stand in double quotes now, mostly behind `the machine said`, `it said` or `the factory says`. So a line that was `exit 1: <words>` is `exit 1: the machine said "<words>"`, or `exit 1: it said "<words>"` for a command of tehas or Incus. Before you upgrade, let the pattern take both forms.
- If a script of yours reads the captured output of an `industry` command: each line that a step prints while it runs begins with `  | ` now. Before you upgrade, let the pattern take both forms.
