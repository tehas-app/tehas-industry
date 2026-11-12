# Tools

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Tools

| Command | What it gives |
| --- | --- |
| `scripts/industry status [industry]` | One line per factory of the industry: `held` (drained or stopped on purpose, with the note), `park`, `idle`, `health`, `unreadable`, `disk`, `stale`, `merges` (a queue to clear and nothing merging to clear it) or `ok`, and why |
| `scripts/factory status` | The factory's state: running, queued, stopped, free slots, health |
| `scripts/factory decisions [n]` | The scheduler's last decisions: what it started, skipped and why |
| `scripts/factory history [issue]` | Ended runs, one JSON object a line |
| `scripts/factory park-evidence <issue>` | Why the last run stopped: its cap, the failing checks, its branch, and work left uncommitted in its kept worktree |
| `scripts/factory follow` | Live events, one line each, until the stream ends |
| `scripts/factory disk [--full]` | Free and total per file system; with `--full`, where the space went (`millwright-disk`) |
| `scripts/factory clean [--dry-run]` | One run of the factory's own cleaner, or what it would take |
| `scripts/factory chain <epic>` | An epic's parts in order: done, in review, running, parked, waiting (on what), can start, not queued; and the chain's head; exits 2 when GitHub was not read, with the read and why on stderr: report the epic as "could not read", never as having no parts |
| `scripts/factory overlap <issue>` | Each running cycle, ready issue and open pull request whose paths meet the paths the issue names (its `[paths: ...]` lists, else its backticked paths), with the shared paths; exits 0 with none, 1 with one, 2 when GitHub was not read (report "could not read", never "no overlap"), 3 when the issue names no paths |
| `scripts/factory stuck` | The factory's open pull requests that are stopped, each with its issue, cap, whether it is a draft, its checks (`checks=ok`, `failing`, `pending`, `none` or `unreadable`: a read GitHub refused is never a pass), when it stopped and for how long (see "Stuck pull requests"); nothing on exit 0 means none is stuck, while exit 2 means GitHub was not read: report the factory as "could not read", never as clean |
| `scripts/factory stale` | The stopped or questioned issues and the factory's pull requests nobody but the millwright touched for `MW_STALE_HOURS`, oldest first, each with who touched it last and, for a pull request, whether it is a conflict takeover (`millwright-brainstorm`) |
| `scripts/mw-mem ask open [--all]` | What waits on the owner: one ask a line (id, time, issue, question, options), which the workshop shows as a row with a button per option. The newest 20, long text cut, then a line naming the issues the rest hold; `--all` prints every ask whole |
| `scripts/mw-mem ask stale` | The asks unanswered for `MW_STALE_HOURS` |
| `scripts/mw-mem hold list [all]` / `hold free <issue>` / `hold add <scope> <who> <lifts-when> <text>` / `hold lift <id> <who>` | The holds on the line, one record the industry's sessions share (see "Holds on the line"); `free` exits 0 when no live hold covers the issue, 2 when one does, any other exit when the record was not read |
| `scripts/factory titles` | Keeps the prefixes of the factory's pull request titles; what it wrote, one a line (see "Stuck pull requests"); exits 2 when GitHub was not read and 3 when the factory's `tehas api` was not read: report "could not read", not "nothing to write" |
| `scripts/factory eras` | Outcomes per agent version (`millwright-improve`) |
| `scripts/queue` / `queue '<move json>'` | Grant mode: the queue's order through `industry-workshop`, which keeps `tehas:next` on what it picks. Bare, it reads: one line of JSON whose `next` is what the queue picks next, in order; `generatedAt` is when GitHub was last read for it and `age` its seconds, so an old reading is not taken for a fresh one. With one argument, a move as JSON such as `{"kind":"loose","issue":9,"at":0}`, it changes the order and reads it again; `scripts/queue --help` lists every move. Any other argument (`queue next`, `queue priority`) exits 64 with that usage |
| `scripts/approvals` | The pass's approval digest (see "One approval digest a pass"): the first 5 issues that wait for a person's approval, in the order the queue would start them, as `approve #<n> <url> <title>`, or `changed #<n> ...` for one listed before whose body was edited since; then `waiting <n> shown <k>`. An issue closed or already carrying `tehas:ready` or `tehas:refine` is left out. Exit 2 when GitHub was not read and 3 when the queue was not: send no digest that pass, and say why |
| `scripts/reserved list` / `reserved is <issue>` / `reserved add <issue>...` / `reserved drop <issue>` / `reserved why <issue>` | The reserved issues; `is` exits 0 when the issue is reserved or a person holds it on GitHub (see "Holds"), 1 when neither, 2 when the hold was not read; `add` reserves more in the local settings, as when another session says it builds an issue by hand, and `drop` takes one back off them (never a person's hold); `why` says where a reservation comes from: the local list, the shared one, or a hold |
| `scripts/release show <tracker>` | A release's parts and their states, merged changes no part covers, and whether it can be tagged (`millwright-release`) |
| `scripts/release take`/`drop <tracker> <n> <reason>`, `release tick <tracker>`, `release shipped <tracker> <tag> <next>` | Move the release's target, with the reason; check the boxes of done parts; after a tag, move the done parts out and rename the tracker |
| `industry-mcp failing-scores [--repo <project>]` | Programme input from cycle scoring: the failing, checked scores of merged cycles, grouped by rubric and label, one JSON group a line, the costliest in run time and then tokens first, a group only once it holds three cycles; each lists its costliest cycles with their reasons. Exit 78 has two causes and only one of them means "go on": **no scoring** (nothing recorded — say "not scored") and **a refused read** (the token was refused — the read knows nothing, so say nothing about the scores). The line cannot tell them apart and neither can the exit code, and today's pass proved the refusal is the commoner cause: two of three same-day attempts answered 78 while the third answered 0, and on a factory where `list-failures` answers 78 for the same token, 78 here is the refusal until proven otherwise. So read the exit code, then prove the distinction before you repeat either word: run the read twice and keep the result only when both agree, and when they do not, name which attempt gave which. Say "not scored" only for an exit 78 that survives a re-run on a token that scores something elsewhere; on a refusal, say the read was refused. Never report "not scored" from a single 78, and never "nothing failing" from either. Same rule for `list-failures`. Reasons quote cycle records: they stay in the passes and the backlog. Read by `millwright-triage` and `millwright-improve`; nothing is filed or merged on a score alone |
| `scripts/file-issue search <words>` | Issues matching the words, in the backlog and every component's repository |
| `scripts/file-issue new <component> <severity> <title> <body-file> [security]` | Files one finding in the backlog, labelled for triage; prints its URL. `security` adds that label |
| `scripts/file-issue comment <backlog-issue> <body-file>` | Comments on one backlog issue, nowhere else; refuses a body that holds a token |
| `scripts/mw-mem triage add/apply/outcome/open/stats` | The backlog's triage on record: one row per item, its verdict, ticket and outcome (`millwright-triage`) |
| `scripts/mw-mem audit next/start/end/list` | The audits of a component: which lens is next, one running audit per lens, when each last ran and what it filed (`millwright-audit`); a bare `list` prints the 20 rows run most lately, `--all` every row |
| `scripts/pseudonym <name>` / `pseudonym list` | A stable, private pseudonym for a real name, for public tickets (`millwright-triage`) |
| `scripts/mw-mem ...` | The memory: cases, outcomes, lessons, actions (run it bare for help) |

`gh` reads and edits issues, labels and pull requests directly.
