#!/usr/bin/env bash
# The tehas adapter: millwright's verbs against one tehas factory.
#
# Run through scripts/factory, which loads the settings and checks the verb.
# MW_REACH picks the way in. With ssh (the default) it needs, beside the
# common settings:
#   MW_SSH_HOST    the factory host
#   MW_SSH_USER    the factory's user
#   MW_SSH_KEY     optional; the key ssh offers
#   MW_ERAS_FILE   optional, for eras: "<ISO time> <image tag>" lines the host
#                  has pruned; default ~/.config/millwright/$MW_FACTORY.eras
# With mcp it reads the factory's read-only MCP server through industry-mcp,
# which needs MW_MCP_URL and MW_MCP_KEY_FILE. MW_FOLLOW_EVERY, optional, is
# the seconds between follow's polls (15 unset). decisions and park-evidence
# print the answer of factory_decisions and factory_park. The verbs the
# server has no tool for exit 69, as does one of those two on a tehas that
# does not serve it yet. chain and overlap read only GitHub, either way; overlap
# runs industry-millwright, which reads it as gh is logged in. takeover runs
# it too, with the ssh settings above. disk and clean run on the machine, so
# over MCP they go through industry's gate, MW_GATE, the SSH host `industry
# workshop create` writes; without it they exit 69 too. stuck and titles read
# GitHub, either way, through industry-millwright, and need MW_FACTORY_LOGIN.
# So does stale, which also takes MW_STALE_HOURS and MW_MILLWRIGHT_LOGIN.
# merges reads GitHub either way too, through industry-millwright, and needs
# MW_FACTORY_LOGIN and takes MW_MERGE_HOURS (48 unset): the hours a merge
# still counts as one, the width of the window "Stop feeding when the line
# waits on merges" asks about. The sweep ends with the same read's three
# counts, so a pass learns them in one call; where the read cannot be made
# the sweep prints no merge line at all, never a zero.
# titles reads `tehas api` over ssh, or through the gate; a read that fails
# writes no title.
#
# Verbs that read the factory's files instead of its API are marked GAP: each
# is a thing to propose for the factory API, not a habit to spread.
# Exit: 0 done, 1 the host did not answer, 64 a bad argument, 69 a verb the
# factory's MCP server has no tool for yet, 77 the MCP server refused the
# request (401, 403, 405, or 502 from its proxy), and for status the health
# page did not answer either, 78 a setting missing. A verb whose empty answer
# means "nothing found" exits 2 when GitHub was not read, with one line on
# stderr naming the factory or its repository, the read and why: chain,
# overlap, stuck, titles, stale and merges. overlap also has 1 an overlap and
# 3 the issue names no paths, 78 no industry-millwright. takeover has its
# own, in scripts/factory's usage, and so have stuck and titles.
set -uo pipefail
reach=${MW_REACH:-ssh}
if [ "$reach" = mcp ]; then
  if ! command -v industry-mcp >/dev/null; then
    echo "millwright: MW_REACH=mcp needs industry-mcp on PATH" >&2
    exit 78
  fi
  # Checked here as well as in industry-mcp, so follow, which reads every
  # other failure as the stream ending, stops on a setting before it starts.
  for v in MW_MCP_URL MW_MCP_KEY_FILE; do
    if [ -z "${!v:-}" ]; then
      echo "millwright: MW_REACH=mcp needs $v" >&2
      exit 78
    fi
  done
  if [ ! -r "$MW_MCP_KEY_FILE" ]; then
    echo "millwright: MW_MCP_KEY_FILE is not readable: $MW_MCP_KEY_FILE" >&2
    exit 78
  fi
else
  for v in MW_SSH_HOST MW_SSH_USER; do
    if [ -z "${!v:-}" ]; then
      echo "millwright: the tehas adapter needs $v" >&2
      exit 78
    fi
  done
fi
SSH=(ssh -l "${MW_SSH_USER:-}" -o BatchMode=yes -o ConnectTimeout=20 -o ServerAliveInterval=60)
if [ -n "${MW_SSH_KEY:-}" ]; then
  SSH+=(-i "${MW_SSH_KEY/#\~/$HOME}" -o IdentitiesOnly=yes)
fi
SSH+=("${MW_SSH_HOST:-}")
# Only the factory's own command, with its settings loaded as a login
# would. Paths are relative to the factory user's home, where ssh starts.
on_host() { "${SSH[@]}" "source ~/tehas/env.sh; $1"; }
num() { case "${1:-}" in '' | 0* | *[!0-9]*) echo "millwright: not an issue number: ${1:-}" >&2; exit 64 ;; esac; }
# A verb the MCP server has no tool for: say which tool tehas lacks.
no_mcp() { echo "millwright: $1 is not available over MCP until tehas has $2" >&2; exit 69; }
# The probe's reading as the sweep's lines. A file system both paths share is
# one line.
disk_lines() {
  awk -v floor="$MW_DISK_FLOOR_BYTES" '$1 == "fs" && !seen[$5]++ { printf "disk %s %s %s %s\n", $5, $3, $4, floor }'
}
# The probe's whole text goes over ssh, so nothing need be installed there.
probe() { "${SSH[@]}" "bash -s -- \"\$HOME\" $1" <"$(dirname "$0")/disk-probe.sh"; }

if [ "$reach" = mcp ]; then
  case "$1" in
    status)
      if [ "${2:-}" = --sweep ]; then
        # A factory a person drained or stopped through industry carries a
        # hold note. It is asked first, so a stopped factory, which answers
        # nothing else, still says it is held. A gate that cannot read the
        # note, or an older one without the verb, is no note: the pass then
        # looks at the factory, the safe side.
        held=""
        if [ -n "${MW_GATE:-}" ]; then
          held=$(ssh "$MW_GATE" "factory hold $MW_FACTORY" 2>/dev/null | grep -m1 '^held ')
        fi
        # A refused /mcp (a key turned away, or 502 from the proxy) is read
        # from the factory's health page instead, after a `source` line;
        # industry-mcp does that and exits 77 only when the page is silent too.
        sweep=$(industry-mcp status-sweep)
        rc=$?
        [ -z "$sweep" ] || printf '%s\n' "$sweep"
        [ -z "$held" ] || printf '%s\n' "$held"
        if [ "$rc" -ne 0 ]; then
          [ -n "$held" ] && exit 0
          exit "$rc"
        fi
        [ -n "${MW_GATE:-}" ] || exit 0
        line=$(ssh "$MW_GATE" "factory disk $MW_FACTORY" | disk_lines)
        printf '%s\n' "${line:-disk unknown}"
        exit 0
      fi
      case "${2:-}" in
        '') exec industry-mcp status ;;
        --json) exec industry-mcp status --json ;;
        *) echo "millwright: status: unknown argument: $2" >&2; exit 64 ;;
      esac
      ;;
    history)
      if [ -n "${2:-}" ]; then
        num "$2"
        exec industry-mcp history --issue "$2"
      fi
      exec industry-mcp history
      ;;
    follow)
      # A poll of the events since the cursor the mark keeps, over and over:
      # the server answers and closes, it does not stream.
      mark="${MW_CONFIG_DIR:-$HOME/.config/millwright}/$MW_FACTORY.follow-mcp"
      # A bad interval would poll the server as fast as it answers.
      every=${MW_FOLLOW_EVERY-15}
      case $every in
        '' | *[!0-9]*) every=0 ;;
      esac
      if [ "$((10#$every))" -lt 1 ]; then
        echo "millwright: MW_FOLLOW_EVERY is whole seconds, at least 1, not ${MW_FOLLOW_EVERY}" >&2
        exit 78
      fi
      while :; do
        industry-mcp events --mark "$mark"
        rc=$?
        [ "$rc" -eq 69 ] && no_mcp follow factory_events
        # A bad argument or a setting (an emptied key file) is not an outage.
        case $rc in 64 | 78) exit "$rc" ;; esac
        [ "$rc" -eq 0 ] || { echo "millwright: the event stream ended" >&2; exit 1; }
        sleep "$((10#$every))"
      done
      ;;
    decisions)
      # The tool's own answer, newest last, as status gives factory_status.
      # Its limit is 1 to 200; the SSH path's default of 15 holds here too.
      n=${2:-15}
      num "$n"
      [ "$n" -le 200 ] || { echo "millwright: decisions reads at most 200, not $n" >&2; exit 64; }
      industry-mcp call factory_decisions "{\"limit\":$n}"
      rc=$?
      [ "$rc" -eq 69 ] && no_mcp decisions factory_decisions
      exit "$rc"
      ;;
    park-evidence)
      # The last stopped run as the park marker and its result log give it:
      # the step, the cap, the cause and the failing check lines. The branch
      # and the kept worktree are not served; the report says so.
      num "${2:-}"
      industry-mcp call factory_park "{\"issue\":$2}"
      rc=$?
      [ "$rc" -eq 69 ] && no_mcp park-evidence factory_park
      exit "$rc"
      ;;
    takeover)
      # Over MCP there is no SSH to read the kept workspace with. The factory
      # finishes the cycle itself when asked on the issue.
      echo "millwright: takeover needs SSH reach; over MCP ask the factory to finish the cycle (the adapter's README, \"Asking the factory to finish\")" >&2
      exit 69
      ;;
    eras) no_mcp eras "factory_sessions with the agent image" ;;
    disk | clean)
      if [ -z "${MW_GATE:-}" ]; then
        echo "millwright: $1 needs industry's gate over MCP: set MW_GATE, or until tehas has a tool for it" >&2
        exit 69
      fi
      case "$1 ${2:-}" in
        'disk ' | 'disk --full' | 'clean ' | 'clean --dry-run') ;;
        *) echo "millwright: $1: unknown argument: ${2:-}" >&2; exit 64 ;;
      esac
      # The gate matches the request whole, so no trailing space. The cleaner
      # logs one line per removal: its closing lines are what a pass reads.
      ssh "$MW_GATE" "factory $1 $MW_FACTORY${2:+ $2}" | tail -n 60
      exit "${PIPESTATUS[0]}"
      ;;
  esac
fi

case "$1" in
  status)
    if [ "${2:-}" = --json ]; then
      on_host 'tehas/bin/tehas status --json'
      exit
    fi
    if [ "${2:-}" != --sweep ]; then
      [ -z "${2:-}" ] || { echo "millwright: status: unknown argument: $2" >&2; exit 64; }
      on_host 'tehas/bin/tehas status' || exit 1
      exit 0
    fi
    # tehas status --json exits 1 on fail or stale and still prints the
    # object, so the output decides, not the exit status.
    j=$(on_host 'tehas/bin/tehas status --json')
    jq -e .api >/dev/null 2>&1 <<<"$j" || { echo "millwright: no status from the factory" >&2; exit 1; }
    # Free is the tightest room that is known: a full slice or an expired
    # limit starts nothing however many slots are free. No room (paused,
    # or no poll yet) is none. The slice's room counts the slot the refresh
    # lane keeps (room.refreshes), which a cycle cannot take.
    jq -r '
      (if .stale then "health stale" else "health \(.state) \(.reasons | join("; "))" end),
      "free \([.room // {} | .cycles, (if .slice == null then null else .slice - (.refreshes // 0) end), .limit | numbers] | if length == 0 then 0 else ([min, 0] | max) end)",
      "waiting \(.demand.waiting // 0)"' <<<"$j" | sed 's/ $//' || exit 1
    # Queued is what the dispatcher could start: demand.waiting counts issues
    # it holds (an open planning session, a blocker still open). Ready issues
    # that are not running or stopped, less those its last poll named with
    # skip or wait. A blocked issue it did not name has its blockers closed.
    # -a: one non-text byte in the log would make grep report "binary file
    # matches" and print no lines, so the count would read as none held.
    held=$(on_host "grep -aE ' (wait|skip) #' ~/tehas/logs/dispatch.log | tail -n 200" |
      awk '{ t[NR] = $1; l[NR] = $0 } END {
        if (NR == 0) exit
        # The last poll: its lines are within three minutes of its newest one.
        cmd = "date -u -d " t[NR] " +%s"; cmd | getline end; close(cmd)
        for (i = NR; i > 0; i--) {
          cmd = "date -u -d " t[i] " +%s"; cmd | getline s; close(cmd)
          if (end - s > 180) break
          split(l[i], w, " "); n = w[3]; sub(/^#/, "", n); sub(/:$/, "", n); print n
        } }' | sort -u)
    gh issue list -R "$MW_REPO" --state open --label tehas:ready --limit 200 --json number,labels \
      --jq '[.[] | select(any(.labels[].name; . == "tehas:running" or . == "needs-human-attention") | not) | .number] | .[]' |
      { grep -cvxF -f <(printf '%s\n' "${held:-none}") || true; } | sed 's/^/queued /'
    # A stop is the newest time the stop label went on. An issue an open
    # pull request closes is in review, not stopped.
    # shellcheck disable=SC2016
    stops=$(gh api graphql -f q="repo:$MW_REPO is:issue is:open label:needs-human-attention" -f query='
      query($q: String!) { search(query: $q, type: ISSUE, first: 50) { nodes { ... on Issue {
        number updatedAt
        closedByPullRequestsReferences(first: 1, includeClosedPrs: false) { totalCount }
        timelineItems(itemTypes: [LABELED_EVENT], last: 20) { nodes { ... on LabeledEvent {
          createdAt label { name } } } } } } } }' |
      jq -r '.data.search.nodes[] | select((.closedByPullRequestsReferences.totalCount // 0) == 0) | . as $i
        | ([.timelineItems.nodes[] | select(.label.name == "needs-human-attention") | .createdAt]
          | last) // $i.updatedAt
        | "stopped \($i.number) \(.)"') || exit 1
    if [ -n "$stops" ]; then
      # A stop whose newest work run was a start the factory refused before
      # any step says `refused`: its cause is only in the park comment. The
      # word is all the history adds, so a history that cannot be read leaves
      # the stops as they are.
      refused=$(on_host 'tehas/bin/tehas history --json' 2>/dev/null |
        jq -r 'reduce (.cycles[] | select(.kind == "work")) as $c ({}; .["\($c.issue)"] = $c)
          | .[] | select(.outcome == "refused" and (.step // "") == "") | .issue' 2>/dev/null)
      awk -v r=" ${refused//$'\n'/ } " '{ print $0 (index(r, " " $2 " ") ? " refused" : "") }' <<<"$stops"
    fi
    line=$(probe brief | disk_lines)
    printf '%s\n' "${line:-disk unknown}"
    # Whether the line is blocked on merges, so a pass learns it from the
    # sweep alone: `waiting` at least `queued` with nothing `merged` in the
    # window is the bottleneck the queue cannot fix (SKILL.md, "Stop feeding
    # when the line waits on merges"). The same read as `factory merges`, over
    # GitHub, so it works over either reach. It is an addition to the sweep,
    # not one of its shared lines: a sweep that cannot make the read prints no
    # line at all, as the disk read prints nothing where no disk read was
    # attempted, so that no pass takes a missing count for a free line (rule
    # 2). A pass that must decide reads `factory merges`, which fails its verb
    # rather than saying nothing.
    if command -v industry-millwright >/dev/null && [ -n "${MW_FACTORY_LOGIN:-}" ]; then
      merges=$(industry-millwright merges --repo "$MW_REPO" --login "$MW_FACTORY_LOGIN" \
        --hours "${MW_MERGE_HOURS:-48}" 2>/dev/null) || merges=
      if [ -n "$merges" ]; then
        sed -n 's/^\(waiting\|merged\|left\) \([0-9][0-9]*\).*/merges \1 \2/p' <<<"$merges"
      fi
    fi
    ;;
  decisions)
    # GAP: the dispatcher's reasons are only in its log.
    n=${2:-15}
    num "$n"
    # -a, for the same reason as the sweep's held read above.
    on_host "grep -aE ' (start|done|wait|skip|drop|tidy) #|ERROR|WARN' ~/tehas/logs/dispatch.log | tail -n $n" || exit 1
    ;;
  history)
    if [ -n "${2:-}" ]; then
      num "$2"
      on_host "tehas/bin/tehas history --json --issue $2" | jq -c '.cycles[]' || exit 1
    else
      on_host 'tehas/bin/tehas history --json' | jq -c '.cycles[]' || exit 1
    fi
    ;;
  park-evidence)
    # GAP: the failing checks of a parked run are only in its workspace and
    # logs; the API gives the cap, not the assertion.
    num "${2:-}"
    n=$2
    # A build that ran out of room fails like a bad change: read this first.
    echo "== disk now (bytes: mount, free, total, floor)"
    line=$(probe brief | disk_lines)
    printf '%s\n' "${line:-disk unknown}"
    echo "== last runs"
    on_host "tehas/bin/tehas history --json --issue $n" |
      jq -r '.cycles[-3:][] | "\(.ended) \(.outcome) step=\(.step) cap=\(.cap // "-") kind=\(.failureKind // "-") provider=\(.provider)"'
    # A person who took tehas:ready off after the run ended took the issue out
    # of the queue on purpose (a hand build, a hold): do not requeue it.
    echo "== label changes by a person since the last end"
    end=$(on_host "tehas/bin/tehas history --json --issue $n" | jq -r '.cycles[-1].ended // empty' 2>/dev/null)
    gh api "repos/$MW_REPO/issues/$n/events?per_page=100" --paginate \
      --jq ".[] | select(.event == \"labeled\" or .event == \"unlabeled\")
        | select((.actor.login // \"\") | test(\"\\\\[bot\\\\]$\") | not)
        | select(.created_at > \"${end:-0}\")
        | \"\\(.created_at) \\(.event) \\(.label.name) by \\(.actor.login)\"" 2>/dev/null |
      # Only the last change of tehas:ready counts: off and on again is a
      # re-approval, not a hold.
      awk 'BEGIN { n = 0 } { print; n++; if ($3 == "tehas:ready") last = $2 }
        END { if (n == 0) print "none"; if (last == "unlabeled") print "tehas:ready was taken off by a person: leave the issue out of the queue" }'
    echo "== park comment"
    gh issue view "$n" -R "$MW_REPO" --json comments \
      --jq '[.comments[] | select(.body | test("pi-rukas:handoff|cycle stopped"))] | last | .body[:900] // "none"'
    # The newest run only: an older run's failures under a new park mislead.
    echo "== failing checks (gate lines from the newest run)"
    on_host "w=~/tehas/work/*-$n; r=\$(ls -t ~/tehas/logs/work-$n-*.jsonl 2>/dev/null | head -1); echo \"run \${r:-none}\"; [ -n \"\$r\" ] || exit 0; out=\$(grep -rhoE 'FAILED: [^\\\\\"]{0,200}|FAIL  [^\\\\\"]{0,120}' \$w/.pi/work-state \"\$r\" \"\$r.err\" 2>/dev/null | sed -E 's/\\\\n.*//; s/ +(ok|skip|FAIL) {2,}.*//' | grep -v 'marker found)' | sort | uniq -c | sort -rn | head -15); echo \"\${out:-none: for a baseline-red park, run the gate on the base in a scratch checkout (README)}\""
    echo "== the run's branch against main"
    on_host "cd ~/tehas/work/*-$n 2>/dev/null && b=\$(git branch --list 'feature/issue-$n-*' | sed 's/^[*+ ]*//' | head -1) && [ -n \"\$b\" ] && echo \"\$b\" && git diff --stat main...\"\$b\" | tail -8 && git status --short | head -5"
    # Work a developer left uncommitted sits in the workspace's own worktree,
    # whose git link names the container's path: read it against main with a
    # scratch index, so nothing in the workspace changes.
    echo "== uncommitted work in the kept worktree"
    on_host "w=\$(ls -d ~/tehas/work/*-$n 2>/dev/null | head -1); t=\$(ls -d \$w/.worktrees/issue-$n-* 2>/dev/null | head -1); [ -n \"\$t\" ] || { echo none; exit 0; }; i=\$(mktemp); cd \"\$t\" && GIT_INDEX_FILE=\$i git --git-dir=\$w/.git --work-tree=. read-tree main && GIT_INDEX_FILE=\$i git --git-dir=\$w/.git --work-tree=. diff --stat main -- . ':!console/target*' ':!target' | tail -8; rm -f \$i"
    ;;
  chain)
    # An epic's parts in order, each with where it is and what it waits for.
    # Parts are the epic's sub-issues, else the issues its own blocked marker
    # names, else the #n of its body's list items. A part's blockers are the
    # last tehas:blocked marker in its comments, as the dispatcher reads them.
    num "${2:-}"
    n=$2 owner=${MW_REPO%%/*} name=${MW_REPO##*/}
    # A read GitHub refuses says so on one line and exits 2: an epic with no
    # parts is also an answer, and the two must not look alike.
    gq() { # what, gh api graphql args...
      local what=$1 out err why=
      shift
      err=$(mktemp) || exit 1
      if ! out=$(gh api graphql "$@" 2>"$err"); then
        why=$(head -n 1 "$err")
        why=${why:-gh failed}
      elif ! jq -e .data >/dev/null 2>&1 <<<"$out"; then
        why="the answer has no data"
      fi
      rm -f "$err"
      if [ -n "$why" ]; then
        echo "millwright: $MW_FACTORY: chain #$n: GitHub not read ($what): $why" >&2
        exit 2
      fi
      printf '%s\n' "$out"
    }
    # shellcheck disable=SC2016  # GraphQL variables, not the shell's
    q='query($o: String!, $r: String!, $n: Int!) { repository(owner: $o, name: $r) { issue(number: $n) {
      title body subIssues(first: 50) { nodes { number } } comments(last: 100) { nodes { body } } } } }'
    epic=$(gq epic -F o="$owner" -F r="$name" -F n="$n" -f query="$q") || exit
    parts=$(jq -r '.data.repository.issue as $e
      | ([$e.subIssues.nodes[].number] | map(tostring)) as $sub
      | ([$e.comments.nodes[].body | capture("tehas:blocked by=(?<b>[0-9,]+)").b] | last // "" | split(",") | map(select(. != ""))) as $mark
      | ([$e.body | split("\n")[] | select(test("^\\s*([-*] |[0-9]+\\. )")) | scan("#([0-9]+)")[0]]) as $list
      | if ($sub | length) > 0 then $sub elif ($mark | length) > 0 then $mark else $list end
      | reduce .[] as $x ([]; if index([$x]) then . else . + [$x] end) | .[]' <<<"$epic") || {
      echo "millwright: $MW_FACTORY: chain #$n: GitHub not read (epic): the answer has no issue" >&2
      exit 2
    }
    echo "#$n epic: $(jq -r '.data.repository.issue.title' <<<"$epic")"
    [ -n "$parts" ] || { echo "no parts found"; exit 0; }
    # shellcheck disable=SC2016  # GraphQL variables, not the shell's
    q='query($o: String!, $r: String!) { repository(owner: $o, name: $r) {'
    for p in $parts; do
      q+=" p$p: issue(number: $p) { number state title labels(first: 20) { nodes { name } }
        comments(last: 50) { nodes { body } }
        closedByPullRequestsReferences(first: 5, includeClosedPrs: false) { nodes { number } } }"
    done
    q+=' } }'
    info=$(gq parts -F o="$owner" -F r="$name" -f query="$q") || exit
    # Each part's blockers, then their states in one more read.
    blockers=$(jq -r '.data.repository[] | select(.state == "OPEN")
      | select([.labels.nodes[].name] | index("tehas:blocked"))
      | [.comments.nodes[].body | capture("tehas:blocked by=(?<b>[0-9,]+)").b] | last // empty
      | split(",")[] | select(. != "")' <<<"$info" | sort -un)
    states='{}'
    if [ -n "$blockers" ]; then
      # shellcheck disable=SC2016  # GraphQL variables, not the shell's
      q='query($o: String!, $r: String!) { repository(owner: $o, name: $r) {'
      for b in $blockers; do q+=" b$b: issueOrPullRequest(number: $b) { ... on Issue { number state } ... on PullRequest { number state } }"; done
      q+=' } }'
      states=$(gq blockers -F o="$owner" -F r="$name" -f query="$q") || exit
      states=$(jq -c '[.data.repository[] | select(. != null) | {key: (.number | tostring), value: .state}] | from_entries' <<<"$states") || exit 1
    fi
    for p in $parts; do
      jq -r --arg p "$p" --argjson st "$states" '.data.repository["p" + $p] as $i
        | if $i == null then "#\($p) not found" else
          ([$i.labels.nodes[].name]) as $l
          | ([$i.comments.nodes[].body | capture("tehas:blocked by=(?<b>[0-9,]+)").b] | last // "" | split(",") | map(select(. != ""))) as $bs
          | (if ($l | index("tehas:blocked")) then $bs else [] end) as $bs
          | ([$bs[] | select(($st[.] // "OPEN") | test("CLOSED|MERGED") | not)]) as $open
          | (if $i.state == "CLOSED" then "done"
             elif ($i.closedByPullRequestsReferences.nodes | length) > 0 then "review #\($i.closedByPullRequestsReferences.nodes[0].number)"
             elif ($l | index("tehas:running")) then "running"
             elif ($l | index("needs-human-attention")) then "parked"
             elif ($l | index("tehas:ready")) | not then "not queued"
             elif ($open | length) > 0 then "waits " + ($open | map("#" + . + " (" + ($st[.] // "open" | ascii_downcase) + ")") | join(", "))
             else "can start" end) as $where
          | "#\($p) \($where)\(if ($l | index("tehas:next")) and $i.state != "CLOSED" then " [next]" else "" end)  \($i.title[0:60])"
          end' <<<"$info"
    done | tee "${TMPDIR:-/tmp}/mw-chain.$$"
    head=$(grep -E '^#[0-9]+ (running|can start)' "${TMPDIR:-/tmp}/mw-chain.$$" | cut -d' ' -f1 | tr '\n' ' ')
    rm -f "${TMPDIR:-/tmp}/mw-chain.$$"
    echo "head: ${head:-none: every open part waits, is parked or is not queued}"
    ;;
  overlap)
    num "${2:-}"
    if ! command -v industry-millwright >/dev/null; then
      echo "millwright: overlap needs industry-millwright on PATH (an industry release has it)" >&2
      exit 78
    fi
    exec industry-millwright overlap --repo "$MW_REPO" "$2"
    ;;
  takeover)
    # GAP: a stopped cycle's work is only in its kept workspace, and the API
    # has no way to get it out, short of asking the factory to finish it (the
    # README's "Asking the factory to finish"). The binary reads it with these
    # ssh settings, and holds the logic.
    num "${2:-}"
    if ! command -v industry-millwright >/dev/null; then
      echo "millwright: takeover needs industry-millwright on PATH (an industry release has it)" >&2
      exit 78
    fi
    exec industry-millwright takeover --repo "$MW_REPO" "${@:2}"
    ;;
  stuck | titles | stale | merges)
    if ! command -v industry-millwright >/dev/null; then
      echo "millwright: $1 needs industry-millwright on PATH (an industry release has it)" >&2
      exit 78
    fi
    if [ -z "${MW_FACTORY_LOGIN:-}" ]; then
      echo "millwright: $1 needs MW_FACTORY_LOGIN, the login the factory opens its pull requests as" >&2
      exit 78
    fi
    who=(--repo "$MW_REPO" --login "$MW_FACTORY_LOGIN")
    if [ "$1" = merges ]; then
      exec industry-millwright merges "${who[@]}" --hours "${MW_MERGE_HOURS:-48}"
    fi
    if [ "$1" = stale ]; then
      who+=(--hours "${MW_STALE_HOURS:-12}")
      [ -z "${MW_MILLWRIGHT_LOGIN:-}" ] || who+=(--ignore "$MW_MILLWRIGHT_LOGIN")
      exec industry-millwright stale "${who[@]}"
    fi
    [ "$1" = titles ] || exec industry-millwright stuck "${who[@]}"
    # The binary reads the features and holds the rule. No answer is an empty
    # input, and it then writes no title.
    if [ "$reach" != mcp ]; then
      api=$(on_host 'tehas/bin/tehas api --json')
    elif [ -n "${MW_GATE:-}" ]; then
      api=$(ssh "$MW_GATE" "factory api $MW_FACTORY")
    else
      api=
    fi
    exec industry-millwright titles "${who[@]}" --api-stdin <<<"$api"
    ;;
  follow)
    # GAP: no event stream in the API; this tails the dispatcher and refresh
    # logs and keeps the lines a person would act on.
    # A watch ends and is started again; what was logged between is replayed
    # from the time of the last line this factory's watch printed.
    mark="${MW_CONFIG_DIR:-$HOME/.config/millwright}/$MW_FACTORY.follow"
    last=$(head -c 32 "$mark" 2>/dev/null | tr -cd '0-9TZ:-')
    on_host "logs=\"\$HOME/tehas/logs/dispatch.log \$HOME/tehas/logs/refresh.log\"; [ -z '$last' ] || tail -q -n 3000 \$logs 2>/dev/null | awk -v t='$last' '/^20[0-9][0-9]-/ && \$1 > t' | sort; tail -q -n0 -F \$logs 2>/dev/null" |
      grep --line-buffered -vE 'lane keeps|^==>|^$' |
      grep --line-buffered -E 'start #|done #|park|conflict|refresh of|ERROR|WARN|failed' |
      # Every poll repeats the pull request count and each dropped refresh.
      # Print a line once, and again only when it changes; errors always,
      # since one that repeats on consecutive polls is the signal. A read loop,
      # not awk: mawk reads a pipe in blocks and held every event of a quiet
      # factory until the stream ended.
      {
        declare -A seen=()
        while IFS= read -r line; do
          t=${line#* }
          case $line in
            *ERROR* | *failed*) ;;
            *) [ -z "${seen[$t]:-}" ] || continue; seen[$t]=1 ;;
          esac
          printf '%s\n' "$line"
          case $line in 20[0-9][0-9]-*) printf '%s\n' "${line%% *}" >"$mark" 2>/dev/null ;; esac
        done
      }
    echo "millwright: the event stream ended" >&2
    exit 1
    ;;
  disk)
    # GAP: the factory reports no disk reading of its own.
    case "${2:-}" in
      '') probe brief || exit 1 ;;
      --full) probe full || exit 1 ;;
      *) echo "millwright: disk: unknown argument: $2" >&2; exit 64 ;;
    esac
    ;;
  clean)
    # GAP: tehasbot's, not yet in the factory API. The cleaner takes only what
    # the host can make again, and holds each issue's lock while it does.
    case "${2:-}" in '' | --dry-run) ;; *) echo "millwright: clean: unknown argument: $2" >&2; exit 64 ;; esac
    on_host "tehas/bin/tehasbot clean ${2:-} 2>&1 | tail -n 60; exit \${PIPESTATUS[0]}"
    ;;
  eras)
    # Run outcomes grouped by the agent image in use when each run started.
    # GAP: the image boundaries come from the host's docker images.
    eras_file=${MW_ERAS_FILE:-${MW_CONFIG_DIR:-$HOME/.config/millwright}/$MW_FACTORY.eras}
    tmp=$(mktemp -d) || exit 1
    trap 'rm -rf "$tmp"' EXIT
    on_host 'tehas/bin/tehas history --json' | jq -c '.cycles[] | select(.kind == "work")' >"$tmp/h" || exit 1
    on_host 'docker images --format "{{.Tag}} {{.CreatedAt}}" tehas/pi-rukas' |
      awk '$1 ~ /^[0-9]{6}-[0-9]{4}$/ {print $2"T"$3"Z", $1}' >"$tmp/e" || exit 1
    [ -r "$eras_file" ] && cat "$eras_file" >>"$tmp/e"
    sort -u "$tmp/e" -o "$tmp/e"
    # Keep what the host showed, so a pruned image still bounds its era.
    [ -s "$tmp/e" ] && mkdir -p "$(dirname "$eras_file")" && cp "$tmp/e" "$eras_file"
    eras=$(while read -r t name; do printf '{"t":%s,"name":"%s"}\n' "$(date -u -d "$t" +%s)" "$name"; done <"$tmp/e" | jq -s -c .)
    jq -s -r --argjson eras "$eras" '
      def era: . as $c | ([$eras[] | select(.t <= ($c.started | fromdateiso8601))] | last | .name) // "before the first known image";
      map(. + {era: era, mins: (((.ended | fromdateiso8601) - (.started | fromdateiso8601)) / 60 | floor)})
      | group_by(.era)[]
      | [.[] | select(.status != 78 and .outcome != "interrupted")] as $r
      | "== \(.[0].era): \($r | length) runs, \([$r[] | select(.pr)] | length) PRs, median \([$r[].mins] | sort | .[length / 2 | floor] // "-") min",
        "   caps: \([$r[] | .cap // "-"] | group_by(.) | map("\(.[0])=\(length)") | join(" "))"
    ' "$tmp/h"
    ;;
esac
