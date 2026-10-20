# Millwright's first loop, a reference

These files are millwright's deciding loop as first built in bash inside
tehas, where it was called the fixer, before the owner moved the deciding
half here on 2026-10-17. They come from the tehas branch `fixer-loop`,
commit `4a8991b`, and keep tehas's names. They are not run from here. Port
what they decide, not how they run.

| File | Was in tehas | What to keep |
| --- | --- | --- |
| `fix` | `libexec/fix`, run as `tehasbot fix` | What waits, the actions, the rules for not just retrying, the decisions file's shape and its checks, the marked comment |
| `fix-prompt.md` | `lib/fix-prompt.md` | The prompt the model reads |
| `fix_test.sh` | `test/fix_test.sh` | The cases: each is a rule the port must keep |
| `tehas-fix.service`, `tehas-fix.timer` | `host/systemd/` | The cadence only |

## What each factory read becomes

The loop ran on the factory's host and read its files. Industry may not
(rule 1). Each read moves to GitHub or the factory API:

| The prototype read | Industry uses |
| --- | --- |
| `state/cycles/<n>.approved.json`, through `tehas_fixer_base` and `tehas_fixer_starts`: who approved, the body's sha256, its starts | `tehas history --json --issue N` (`by`, `how`) and the issue's label events. The factory's refusal comment is the last word |
| `state/cycles/<n>.history.jsonl` and `tehas_park_signature`: what makes two parks the same | `tehas history --json --issue N`: step, cap, park reason, failure, provider. The signature is industry's own |
| `tehas_cycle_running`, `state/plan-<n>.json` | `tehas status --json` (`running`), and the `tehas:running` and `tehas:planning` labels |
| `state/fix/<issue>.json`, its own past decisions | Industry's own store, across every factory |
| `TEHAS_FIXER_TOKEN` in the factory's `~/.config/tehas/env` | Industry's secrets. No factory holds millwright's token |
| `PI_ENSEMBLE_SUBAGENT_*`, the sandbox image, `tehas.slice` | A sandbox of industry's own, its model calls through the model gateway |

The contract it relied on, the marker
`<!-- tehas:fixer issue=<n> action=retry|change|person -->` and the labels
`tehas:ready` and `tehas:fixer-escalated`, stays as it is: tehas reads
`retry` and `change` (see the spec, "Millwright").
