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
| `scripts/factory park-evidence <issue>` | Why the last run stopped: its cap and the failing checks. The run's branch and its uncommitted work are not read |
| `scripts/factory follow` | Live events, one line each, until the stream ends |
| `scripts/factory disk [--full]` | Free and total per file system; with `--full`, where the space went (`millwright-disk`) |
| `scripts/factory clean [--dry-run]` | One run of the factory's own cleaner, or what it would take |
| `scripts/factory chain <epic>` | An epic's parts in order, after a line that says where they came from (its sub-issues, its own blocked marker, or the issues its body's list names when it has neither, and "no parts found" with why): done, in review, running, parked, waiting (on what), held (on a blocker it cannot name: a marker or a link list that does not read, or a link to another repository), can start, not queued; a pull request the list cites, an issue of another repository and a number that does not read each say so on their own line and are never the head; and the chain's head; exits 2 when the adapter was not read, with the read and why on stderr: report the epic as "could not read", never as having no parts |
| `scripts/factory overlap <issue>` | Each running cycle, ready issue and open pull request whose paths meet the paths the issue names (its `[paths: ...]` lists, else its backticked paths outside what it marks out of scope; a git ref such as `origin/main` is never a path), with the shared paths; exits 0 with none, 1 with one, 2 when the adapter was not read (report "could not read", never "no overlap"), 3 when the issue names no paths |
| `scripts/factory blockers` | The dead ends of the factory's queue, by the last sync of industry's workshop: that the factory is paused; what the factory itself says holds its starts, such as the limit that `tehas drain` sets; the issues that wait behind another one because both may change the same files; each issue that only a person can free and that holds others, with those; for issues that wait on each other, one circle and the link that a person has to cut; the links the workshop takes back by itself and those that stay; exits 0 with no dead ends, which is not that an issue can start (the factory can be paused or held, and one that waits for a person and holds no other is none), 1 with dead ends and 2 when the queue was not read: report "could not read", not "nothing stands" |
| `scripts/factory stuck` | The factory's open pull requests that are stopped, each with its issue, cap, whether it is a draft, its checks (`checks=ok`, `failing`, `pending`, `none` or `unreadable`: a read the adapter refused, or a check that ended in a word industry does not know, is never a pass), when it stopped and for how long (see "Stuck pull requests"); nothing on exit 0 means none is stuck, while exit 2 means the adapter was not read: report the factory as "could not read", never as clean |
| `scripts/factory stale` | The stopped or questioned issues and the factory's pull requests nobody but the millwright touched for `MW_STALE_HOURS`, oldest first, each with who touched it last and, for a pull request, whether it is a conflict takeover (`millwright-brainstorm`) |
| `scripts/mw-mem ask open [--all]` | What waits on the owner: one ask a line (id, time, issue, question, options), which the workshop shows as a row with a button per option. Each ask's issue and pull request (`ask add --pr <n>`) are read through the adapter first. An ask whose issue is closed or whose pull request is merged is not a row: a line in brackets names it and the answer that settles it. An ask not read is named the same way, still holds its issue, and the verb exits 1: report it as "could not read", never as live or gone. The newest 20, long text cut, then a line naming the issues the rest hold; `--all` prints every ask whole |
| `scripts/mw-mem ask stale` | The asks unanswered for `MW_STALE_HOURS`, read as `ask open` reads them. Then, in brackets, each open issue whose last ask was answered that long ago and which still carries `needs-human-attention` or `tehas:question`, or has not changed since the answer: ask again, or report it held by that answer |
| `scripts/mw-mem ask add <issue> "<question>" "<choices>" [--pr <n>]` / `ask restate <id> "<question>" "<choices>"` / `ask answer <id> "<answer>"` | Record an ask (refused, exit 1, on a closed issue or one the adapter did not answer; said on stderr when the pull request has merged), ask the same decision in better words (the ask stays open with its id), or record the owner's answer (refused, exit 64, when it ends in `?`, lists choices or says it restates) |
| `scripts/mw-mem adopt <industry>` | This factory's rows stamped with another industry's name take `MW_INDUSTRY`. `case open`, `ask open`, `ask stale`, `hold list` and `hold free` exit 1 with a last line `unread <n> rows under another industry name` while such rows exist; adopt them only once the owner says they are this factory's |
| `scripts/mw-mem hold list [all]` / `hold free <issue>` / `hold add <scope> <who> <lifts-when> <text>` / `hold lift <id> <who>` | The holds on the line, one record the industry's sessions share (see "Holds on the line"); `free` exits 0 when no live hold covers the issue, 2 when one does, any other exit when the record was not read |
| `scripts/factory titles` | Keeps the state labels of the factory's pull requests (and takes old title prefixes off); what it wrote, one a line (see "Stuck pull requests"); exits 2 when the adapter was not read and 3 when the factory's `tehas api` was not read: report "could not read", not "nothing to write" |
| `scripts/factory eras` | Outcomes per agent version (`millwright-improve`) |
| `scripts/queue` / `queue '<move json>'` | The queue's order through `industry-workshop`, which sends its ranking to the factory with `tehas order set --only`. Bare, it reads: one line of JSON whose `next` is what the queue picks next, in order; `generatedAt` is when the adapter was last read for it and `age` its seconds, so an old reading is not taken for a fresh one. With one argument, a move as JSON such as `{"kind":"loose","issue":9,"at":0}`, it changes the order and reads it again; `scripts/queue --help` lists every move. Any other argument (`queue next`, `queue priority`) exits 64 with that usage |
| `scripts/approvals` | The pass's approval digest (see "One approval digest a pass"): the first 5 issues that wait for a person's approval, in the order the queue would start them, as `approve #<n> <url> <title>`, or `changed #<n> ...` for one listed before whose body was edited since; then `waiting <n> shown <k>`. An issue closed or already carrying `tehas:ready` is left out. Exit 2 when the adapter was not read and 3 when the queue was not: send no digest that pass, and say why |
| `scripts/reserved list` / `reserved is <issue>` / `reserved add <issue>...` / `reserved drop <issue>` / `reserved why <issue>` | The reserved issues; `is` exits 0 when the issue is reserved or a person holds it on the code host (see "Holds"), 1 when neither, 2 when the hold was not read; `add` reserves more in the local settings, as when another session says it builds an issue by hand, and `drop` takes one back off them (never a person's hold); `why` says where a reservation comes from: the local list, the shared one, or a hold |
| `scripts/release show <tracker>` | A release's parts and their states, merged changes no part covers, and whether it can be tagged (`millwright-release`). More than 200 pull requests merged since the last release is a failure, never a list cut short: name a later tag with `--since` |
| `scripts/release take`/`drop <tracker> <n> <reason>`, `release tick <tracker>`, `release shipped <tracker> <tag> <next>` | Move the release's target, with the reason; check the boxes of done parts; after a tag, move the done parts out and rename the tracker. Each writes only over the text it read: an edit someone made meanwhile is read again and the edit tried once more; a second one stops it, exit 1, nothing written. Exit 76: the new text is the person's to put in ("Exit 76" below) |
| `scripts/release tag [<tag>] [--stuck-after <minutes>]` | A tag (the newest when none is named) and its release: `published`, `pending` while the release workflow may still run, `stuck` once the tag is older than the bound (60 minutes unless given) with no release, or `not-read`. Only `stuck` is a finding, and the line names its bound; `not-read` is neither a pending nor a stuck release |
| `scripts/file-issue search <words>` | Issues matching the words, in the backlog and every component's repository; refuses words that hold a token or key |
| `scripts/file-issue new <component> <severity> <title> <body-file> [security]` | Files one finding in the backlog, labelled for triage; prints its URL. `security` adds that label. Refuses a title or body that holds a token or key |
| `scripts/file-issue comment <backlog-issue> <body-file>` | Comments on one backlog issue, nowhere else; refuses a body that holds a token or key. `new` and `comment` exit 76 on a public backlog beside a private repository: the text is the person's to post ("Exit 76" below) |
| `scripts/audit-agent <clone> <brief-file>` | Starts an audit's agent, `MW_AUDIT_AGENT` from the factory's settings, in the audit's own clone, in a bubblewrap sandbox where no credential of the pass exists, with `MW_AUDIT=1` (`millwright-audit`, "One audit"); exits 78 when the setting is missing, `MW_AUDIT_AGENT_KEEP` or `MW_AUDIT_AGENT_ENV` is refused, a descriptor is left open, or the host cannot make the sandbox |
| `scripts/mw-mem triage add/apply/outcome/open/stats` | The backlog's triage on record: one row per item, its verdict, ticket and outcome (`millwright-triage`) |
| `scripts/mw-mem audit next/start/end/list` | The audits of a component: which lens is next, one running audit per lens, when each last ran and what it filed (`millwright-audit`); a bare `list` prints the 20 rows run most lately, `--all` every row |
| `scripts/pseudonym <name>` / `pseudonym list` | A stable, private pseudonym for a real name, for public tickets (`millwright-triage`) |
| `scripts/mw-mem ...` | The memory: cases, outcomes, lessons, actions (run it bare for help) |

The twelve verbs of `industry-millwright` read and edit items, marks and
changes directly, on `MW_REPO` unless `--repo` names `MW_BACKLOG` or one of
`MW_COMPONENTS`; `search` names its backlog in its own arguments, which the
settings need not name. None merges, tags, releases or pushes.

| Command | What it gives |
| --- | --- |
| `industry-millwright change <n>` | One line for a change, its head's checks read with it: `state=`, `merged=`, `draft=`, `conflict=`, `head=`, `reviews=`, `checks=` and the title; a field whose own read failed prints `unread`, and the rest of the line still prints |
| `industry-millwright changes <branch>` | The changes whose head is that branch, open, merged and closed, oldest filed first, one a line: number, `state=`, `draft=` and the title; nothing on exit 0 means none, while exit 2 means the code host was not read |
| `industry-millwright issue <n> [--body \| --comments]` | An item's state and title; with `--body`, its body alone; with `--comments`, its comments, oldest first: `comment by=<login> at=<ISO>`, then the text, each line set in by two spaces. Nothing on exit 0 means none; past the newest 100 it says on stderr that there are older. An issue's only: for a pull request it exits 2, and no verb gives its comments or the text of its reviews |
| `industry-millwright branch <name>` | The commit a branch stands at, alone on a line; exit 1 when there is no such branch |
| `industry-millwright epics` | The open epics whose approve mark moved, one event a line, oldest epics first: `#<n> approved by=<login> at=<ISO> <title>`, or the same with `set back` |
| `industry-millwright list [--without <mark>]` | The open items, oldest filed first, one a line: number, marks, title |
| `industry-millwright search <backlog> <words>` | The open and closed items of that backlog whose title or text holds the words, the first 100 of them, one a line: number, `state=` and the title; past 100 it says on stderr that there are more; the backlog is the `owner/repo` the call names, for a factory whose settings name no `MW_BACKLOG`; refuses words that hold a token or key |
| `industry-millwright edit <n> --body-file <f>` | Replaces an item's body with the file's, at the revision just read; prints the link |
| `industry-millwright comment <n> <f>` | One note, read from the file, on the item; prints the link |
| `industry-millwright mark <n> +<word> \| -<word>` | Puts a mark word on an item or takes it off; a word no mark answers to is refused; prints nothing |
| `industry-millwright open <title> <f>` | Files an item with that title and the file's text as its body; prints the link |
| `industry-millwright close <n> done \| dropped` | Closes an item, `dropped` when nothing will come of it; prints nothing |

Exits: 0 read or written, 1 a write failed or (branch) no such branch, 2 a
read not answered, 64 bad argument, 65 the text or the title of an edit, a
comment or a new item looks like it holds a token or key, 76 not posted: the
repository is public (below), 77 a write from an audit's agent (`MW_AUDIT`
set), 78 a setting missing or malformed, or the repository is not `MW_REPO`,
`MW_BACKLOG` or one of `MW_COMPONENTS`.

Exit 76, of these verbs, `file-issue` and `release`: the text was not posted,
and it is the person's to post. Give them what was printed, whole, in a code
block whose fence is longer than any fence in the text, and do not try again.
Do nothing that builds on that write: no `tehas:plan`, no `tehas:finish` and no
other label, and no memory of it as done, until the person says that it is
posted.
