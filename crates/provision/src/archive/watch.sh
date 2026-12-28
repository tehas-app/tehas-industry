# shellcheck shell=bash
# Runs an export and ends it before it fills the disk (watch.rs):
#   bash -c <this> watch <the run's directory> <the export, a line for bash>
# The exit code is the export's own, or 108 when it was ended for room and 109
# when the room could not be measured. What the watch says is the last line of
# standard output, after what the export wrote there: of standard error industry
# keeps the first line alone, which is tehas's own where it wrote one. One shell
# both starts the export and looks at the room, and the kernel kills the export
# when this shell dies. A shell that is only stopped looks no more, and the
# export has the bound alone.
set -m
exec 3>&2 2>/dev/null </dev/null
d=$1

# The free KiB where the directory is; fails when df does, says something odd or
# does not answer.
free() {
  timeout --kill-after=1 5 df -Pk -- "$d" | {
    read -r _
    read -r _ _ _ a _
    case $a in '' | *[!0-9]*) exit 1 ;; esac
    echo "$a"
  }
}
# The export is a process group of its own, so its children end with it.
end_export() {
  kill -TERM -- "-$e"
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    kill -0 -- "-$e" || return
    sleep 0.5
  done
  kill -KILL -- "-$e"
}

# The kernel is asked for that kill only once setpriv runs, so an export whose
# watch had died before then does not begin.
setpriv --pdeathsig KILL bash -c '[ "$PPID" = "$0" ] && exec bash -c "$1"' \
  "$$" "$2" 2>&3 3>&- &
e=$!
# Held by nothing here after this: a command left behind by a watch that was
# killed would keep whoever reads it waiting.
exec 3>&-
trap 'end_export; exit 143' TERM INT HUP

floor='' f='' odd=0 missed='' why=''
while kill -0 "$e"; do
  # The parent holds the bound: with it gone nothing else would end this.
  [ -d "/proc/$PPID" ] || why=parent
  if f=$(free); then
    odd=0
    if [ -z "$floor" ]; then
      floor=$((f / 2))
      [ "$floor" -le 10485760 ] || floor=10485760
    fi
    [ "$f" -ge "$floor" ] || why=room
  else
    missed=yes
    odd=$((odd + 1))
    [ "$odd" -lt 10 ] || why=unread
  fi
  if [ -n "$why" ]; then
    end_export
    break
  fi
  # Waited for, since a trap runs only once a command in front has ended.
  sleep 1 >/dev/null &
  wait "$!"
done
wait "$e"
c=$?

if [ -n "$why" ] && [ "$c" != 0 ]; then
  read -r k _ < <(du -sk -- "$d")
  held="the run's directory held $((k / 1024)) MiB"
  if [ "$why" = unread ]; then
    printf '\n%s\n' "the free room of $d could not be measured; $held"
    exit 109
  fi
  printf '\n%s\n' "$held, and $((f / 1024)) MiB were free"
  exit 108
fi
if [ -n "$missed" ] && [ "$c" = 0 ]; then
  printf '\n%s\n' "the free room was not read each time while the export ran"
fi
exit "$c"
