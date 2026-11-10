#!/usr/bin/env bash
# What a tehas factory's disk holds. It reads and changes nothing. Runs on the
# factory's machine as its user, sent over SSH by `industry-millwright factory` and through
# industry's gate by crates/industry/src/backend.rs, so both get one text.
#
# Usage: disk-probe.sh <home> <brief|full>
#   fs <path> <free bytes> <total bytes> <mount>   ~/tehas and Docker's root
# and with full, biggest first, directories nested in one another:
#   place <bytes> <path>
#   docker <type> <count> <size> <reclaimable>     docker system df
#   stopped <container> <status>                   containers left behind
#   cut <what>                                     a read that ran out of time
#
# Exit: 0 it read; 1 no file system could be read.
set -u
home=$1 mode=$2
export HOME=$home

fs() {
  df -Pk -- "$1" 2>/dev/null |
    awk -v p="$1" 'NR == 2 { printf "fs %s %.0f %.0f %s\n", p, $4 * 1024, $2 * 1024, $6 }'
}

out=$(fs "$home/tehas")
root=$(timeout 20 docker info --format '{{.DockerRootDir}}' 2>/dev/null)
[ -z "$root" ] || out+=$'\n'$(fs "$root")
out=$(sed '/^$/d' <<<"$out")
[ -n "$out" ] || exit 1
printf '%s\n' "$out"
[ "$mode" = full ] || exit 0

# Deep enough to name a target/ inside a kept workspace or a session's state.
timeout 240 nice -n 19 du -xk --max-depth=5 "$home" 2>/dev/null | sort -rn | head -n 60 |
  awk '{ b = $1 * 1024; sub(/^[0-9]+[ \t]+/, ""); printf "place %.0f %s\n", b, $0 }'
[ "${PIPESTATUS[0]}" -ne 124 ] || echo "cut du: the sizes above are partial"
timeout 30 docker system df --format 'docker {{.Type}} {{.TotalCount}} {{.Size}} {{.Reclaimable}}' 2>/dev/null ||
  echo "cut docker system df"
timeout 30 docker ps -a --filter status=exited --filter status=created --filter status=dead \
  --format 'stopped {{.Names}} {{.Status}}' 2>/dev/null || echo "cut docker ps"
exit 0
