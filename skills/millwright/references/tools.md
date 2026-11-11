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
| `scripts/factory takeover <issue>` | From a checkout of the repository, moves a stopped run's work to a new branch in a new worktree, runs the checks, and prints the verdict and the pull request's text; pushes nothing; SSH reach only (see "Unstick a stopped run") |
| `scripts/factory stuck` | The factory's open pull requests that are stopped, each with its issue, cap, whether it is a draft, its checks (`checks=ok`, `failing`, `pending`, `none` or `unreadable`: a read GitHub refused is never a pass), when it stopped and for how long (see "Stuck pull requests"); nothing on exit 0 means none is stuck, while exit 2 means GitHub was not read: report the factory as "could not read", never as clean |
| `scripts/factory stale` | The stopped or questioned issues and the factory's pull requests nobody but the millwright touched for `MW_STALE_HOURS`, oldest first, each with who touched it last and, for a pull request, whether it is a conflict takeover (`millwright-brainstorm`) |
| `scripts/factory merges` | Whether the line waits on merges: the factory's pull requests waiting for a person, the ones GitHub says it merged in `MW_MERGE_HOURS`, and the owner's merge list with what merges first (see "Stop feeding when the line waits on merges") |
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
| `industry-mcp failing-scores [--repo <project>]` | Programme input from cycle scoring: the failing, checked scores of merged cycles, grouped by rubric and label, one JSON group a line, the costliest in run time and then tokens first, a group only once it holds three cycles; each lists its costliest cycles with their reasons. Exits 78 when the industry runs no engineer: say "not scored", never "nothing failing". Reasons quote cycle records: they stay in the passes and the backlog. Read by `millwright-triage` and `millwright-improve`; nothing is filed or merged on a score alone |
| `scripts/file-issue search <words>` | Issues matching the words, in the backlog and every component's repository |
| `scripts/file-issue new <component> <severity> <title> <body-file> [security]` | Files one finding in the backlog, labelled for triage; prints its URL. `security` adds that label |
| `scripts/file-issue comment <backlog-issue> <body-file>` | Comments on one backlog issue, nowhere else; refuses a body that holds a token |
| `scripts/mw-mem triage add/apply/outcome/open/stats` | The backlog's triage on record: one row per item, its verdict, ticket and outcome (`millwright-triage`) |
| `scripts/mw-mem audit next/start/end/list` | The audits of a component: which lens is next, one running audit per lens, when each last ran and what it filed (`millwright-audit`); a bare `list` prints the 20 rows run most lately, `--all` every row |
| `scripts/pseudonym <name>` / `pseudonym list` | A stable, private pseudonym for a real name, for public tickets (`millwright-triage`) |
| `scripts/mw-mem ...` | The memory: cases, outcomes, lessons, actions (run it bare for help) |

`gh` reads and edits issues, labels and pull requests directly.
