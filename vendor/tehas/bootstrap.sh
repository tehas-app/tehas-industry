#!/usr/bin/env bash
# Prepare a fresh host for tehas: everything tehas and pi-rukas need, at the
# versions in host/versions.env, and pi-rukas at the commit PI_RUKAS_FOLLOW
# names (console rukas target): the instance's, as the sandbox image follows it,
# else the one in versions.env. Safe to run again: a tool already at its version is skipped, one at
# another version is replaced. An npm tool counts as present only when its
# pinned tree is installed too.
#
#   sudo ./bootstrap.sh root <user> [--root-only] [--repo <owner/name>]
#                           [--move <id> <path>] [<upstream options>]
#                                     the user if missing, system packages,
#                                     Docker on the systemd cgroup driver, the
#                                     docker group and lingering for <user>,
#                                     the slice, the plugin part, then the user
#                                     part as <user> in the same run, unless
#                                     --root-only
#   sudo ./bootstrap.sh plugins <user> [--repo <owner/name>] [--move <id> <path>]
#                           [<upstream options>]
#                                     the system users, directories, units and
#                                     sudo rule that run plugins for the
#                                     instance of <user>; --repo is the
#                                     instance's TEHAS_REPO, which the adapter
#                                     host's unit carries, kept from it when
#                                     not given; --move first records that the
#                                     instance <id> moved to <path>
#     <upstream options>, each at most once, kept from the adapter host's
#     unit when none is given, as --repo is:
#       --upstream direct     the unit names no upstream: no caller reads
#                             GitHub of its own, and the part writes the
#                             drop ins and the adapter socket file wherever
#                             the unit stands, upstream or none; the host's
#                             unit denies the refused ranges as its direct
#                             wire refuses them
#       --upstream <https url> --upstream-spki "<pin>[ <pin>]"
#           --upstream-cert <abs path> --upstream-cert-key <abs path>
#                             the instance's TEHAS_ADAPTER_UPSTREAM, its
#                             _SPKI, _CERT and _CERT_KEY: the unit carries the
#                             upstream and its pins and loads the two files,
#                             root's in /etc/tehas/upstream/<user>/, as the
#                             credentials upstream-cert and upstream-key
#   sudo ./bootstrap.sh slice         the systemd slice the sandbox containers
#                                     run in, its unit and the udev rule that
#                                     reloads systemd when memory is added
#   ./bootstrap.sh user               the rest, as the tehas user, under that
#                                     user's home; ends with pi-rukas
#                                     once a console is there to name its commit:
#                                     a release's, or the one install.sh puts in
#                                     ~/tehas/libexec, so a checkout runs it again
#                                     after install.sh; on an installed host, also
#                                     the sandbox image moved to that pi-rukas
#                                     (sandbox/build.sh --if-moved)
#   sudo ./bootstrap.sh dev <user> [<login>...]
#                                     let other accounts on the host start a
#                                     session with "tehas dev", run as <user>
#   sudo ./bootstrap.sh clock         keep the clock right on a restored VM:
#                                     qemu-guest-agent on a VM, and chrony set
#                                     to step the clock at any time after boot
#   ./bootstrap.sh adapter-unit <id> <instance directory> <owner/name>
#                           [<upstream options>]
#                                     change nothing; print the adapter host's
#                                     unit as the plugins part writes it from
#                                     these values for the account that asks,
#                                     so install.sh can compare it with the
#                                     one that stands
#   ./bootstrap.sh check              change nothing; one line per tool with
#                                     the version found and the one expected,
#                                     and one each for the slice, its rule and
#                                     its reload unit
#
# It does not create credentials, clone the product or install tehas itself:
# see the manual's bootstrap page for the steps around it.
#
# Supported: Ubuntu 26.04 on x86_64. It stops elsewhere.
#
# What `user` owns and will replace: Node and Bun from release archives;
# Pi, ctx7 and parallel-cli from the npm trees pinned in host/npm; Rust, vipune
# and oo; codebase-memory-mcp; the pi-rukas clone, moved to the commit
# PI_RUKAS_FOLLOW names (the newest tag of the line in versions.env by default)
# on every run; an instance's PI_RUKAS_FOLLOW in instance.env wins. System packages are not
# pinned: `root` installs what the distribution offers and `check` only requires
# them to be present.
#
# Exit: 0 done, or check found everything; 1 something failed or check found
# a tool missing or at another version; 64 usage, an upstream option out of
# its form or set, or slice not run as root; 78 user or check, and the
# instance's settings do not load, or root or plugins, and a source of an
# upstream credential is not a file of root's that root can read, or the
# key's file has a bit for its group or others.
set -euo pipefail

root=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=host/versions.env
. "$root/host/versions.env"

os_release=${BOOTSTRAP_OS_RELEASE:-/etc/os-release}
packages=(docker.io docker-compose-v2 docker-buildx git jq curl openssl rsync util-linux
  minisign shellcheck unzip xz-utils build-essential pkg-config libssl-dev musl-tools)

die() { echo "bootstrap: $*" >&2; exit 1; }

# A download breaks in transit now and then: a TLS read cut short, a mirror
# caught mid-sync. A step run through here is tried once more after a pause, as
# the sandbox build tries its apt steps, and a second failure is the step's
# failure as before: the apt steps, the files checked against versions.env,
# npm ci, cargo install, the codebase-memory installer and the fetches of the
# pi-rukas clone. The clone itself, the Rust toolchain and ls-remote are tried
# once. The retry is said on a line of its own.
again_wait=30
again() { # <what> <command> [<arg>...]
  local what=$1
  shift
  "$@" && return 0
  echo "bootstrap: the download of $what failed, trying once more in $again_wait seconds" >&2
  sleep "$again_wait"
  "$@"
}
# <command> [<arg>...]: run it with what it says on either stream in $why, the
# words of its last try when again runs it.
with_why() { why=$("$@" 2>&1); }

supported() {
  local id="" version="" arch
  # shellcheck source=/etc/os-release  # $os_release holds this unless a test names a stand-in
  [ -r "$os_release" ] && id=$(. "$os_release" && echo "${ID:-}") && version=$(. "$os_release" && echo "${VERSION_ID:-}")
  arch=$(uname -m)
  [ "$id" = ubuntu ] && [ "$version" = 26.04 ] && [ "$arch" = x86_64 ] ||
    die "this host is ${id:-unknown} ${version:-?} on $arch; bootstrap.sh supports Ubuntu 26.04 on x86_64 only"
}

# --- root ---------------------------------------------------------------------
do_root() {
  local user=${1:-} only="" move=() repo=() rc
  local usage="usage: sudo ./bootstrap.sh root <user> [--root-only] [--repo <owner/name>] [--move <id> <path>] $up_usage"
  [ -n "$user" ] || { echo "$usage" >&2; exit 64; }
  shift
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --root-only) only=$1; shift ;;
      --repo) [ "$#" -ge 2 ] || { echo "$usage" >&2; exit 64; }; repo=("$2"); shift 2 ;;
      --move) [ "$#" -ge 3 ] || { echo "$usage" >&2; exit 64; }; move=("$2" "$3"); shift 3 ;;
      --upstream | --upstream-spki | --upstream-cert | --upstream-cert-key)
        if [ "$#" -lt 2 ] || ! upstream_opt "$1" "$2"; then echo "$usage" >&2; exit 64; fi
        shift 2 ;;
      *) echo "$usage" >&2; exit 64 ;;
    esac
  done
  upstream_given
  [ "$(id -u)" = 0 ] || die "the root part must run as root: sudo ./bootstrap.sh root $user"
  [[ $user =~ ^[a-z_][a-z0-9_-]*$ ]] || die "not a plain account name: $user"
  supported
  upstream_sources
  # The plugin part is checked whole before the first package is installed,
  # and again just before it is made, after the slice.
  plug_root=1
  [ "${#repo[@]}" = 0 ] || plugin_repo "${repo[0]}"
  [ "${#move[@]}" = 0 ] || plugin_move "${move[@]}"
  if id "$user" >/dev/null 2>&1; then plugin_plan "$user"; fi
  if ! id "$user" >/dev/null 2>&1; then
    useradd -m -s /bin/bash "$user" || die "could not make the user $user"
    echo "bootstrap: made the user $user"
  fi
  export DEBIAN_FRONTEND=noninteractive
  again "the package lists" apt-get update -qq
  again "the system packages" apt-get install -y -qq "${packages[@]}"
  usermod -aG docker "$user"
  loginctl enable-linger "$user"
  systemctl enable --now docker >/dev/null
  docker_systemd_driver || exit 1
  # A Docker that is not on the systemd driver yet does not fail this part.
  rc=0
  slice_install || rc=$?
  case "$rc" in
    0) ;;
    3) echo "bootstrap: run sudo ./bootstrap.sh slice once Docker uses the systemd driver" ;;
    *) exit 1 ;;
  esac
  plugin_plan "$user"
  plugin_apply "$user"
  if [ "$only" = --root-only ]; then
    echo "bootstrap: root part done. Next, as $user: ./bootstrap.sh user"
    docker_group_services "$user"
    plugin_last_word
    return 0
  fi
  echo "bootstrap: root part done. Running the user part as $user"
  # A new login session reads the groups again, so the user part has the
  # docker group now. A session of $user that was already open does not.
  runuser -l "$user" -c "$(printf '%q' "$root/bootstrap.sh") user" || {
    rc=${plug_unproven:-$plug_note}
    die "the user part failed; run it again as $user: $root/bootstrap.sh user${rc:+. Beside that, $rc}"
  }
  echo "bootstrap: done. A shell $user already had open gets the docker group at its next login."
  docker_group_services "$user"
  # The host is set up whole, and what it does not give is the last word.
  plugin_last_word
}

# The services of $1 run under its user manager. One that ran before this
# script gave the group docker keeps its old groups, and Docker refuses every
# service of it. Starting it again ends the user's services, so that is left to
# a person. Says nothing where the manager has the group or does not run.
docker_group_services() { # <user>
  local uid pid gid manager groups
  uid=$(passwd_of "$1" | cut -d: -f3)
  gid=$(group_of docker | cut -d: -f3)
  manager=user@$uid.service
  pid=$(unit_show "$manager" -p MainPID) || return 0
  pid=${pid#MainPID=}
  [ -n "$gid" ] && groups=$(grep ^Groups: "/proc/${pid:-0}/status" 2>/dev/null) || return 0
  ! grep -qE "[[:space:]]$gid([[:space:]]|\$)" <<<"$groups" || return 0
  echo "bootstrap: the services of $1 may not use Docker yet: $manager ran before $1 was in the group docker. Run sudo systemctl restart $manager before the factory is started. It ends every service of $1, a running cycle too: where a factory runs, first tehas drain --wait 3600 as $1, go on only when it ends with \"drained: no cycle is running\" and tehas status shows no planning turn, and tehas limit clear after it. It worked when this names docker: sudo systemd-run --quiet --pipe --wait --user --machine=$1@ id -nG"
}

# Docker on cgroup v2 with the cgroupfs driver cannot put a container in a
# slice. Name the systemd driver in daemon.json, keeping every other setting,
# and restart Docker. cgroup v1 cannot be fixed here and is left to the slice
# step to report. Returns 1 when daemon.json is not JSON or a step failed.
daemon_json=${BOOTSTRAP_ETC:-/etc}/docker/daemon.json
docker_systemd_driver() {
  local answer driver version tmp kept
  answer=$(docker info --format '{{.CgroupDriver}} {{.CgroupVersion}}' 2>/dev/null) || answer=""
  read -r driver version _ <<<"$answer" || true
  [ "$driver" != systemd ] && [ "$version" = 2 ] || return 0
  if [ -e "$daemon_json" ] && ! jq -e . "$daemon_json" >/dev/null 2>&1; then
    echo "bootstrap: $daemon_json is not JSON; it was left as it is. Add \"exec-opts\": [\"native.cgroupdriver=systemd\"] by hand and run this again" >&2
    return 1
  fi
  tmp=$(mktemp)
  { if [ -e "$daemon_json" ]; then cat "$daemon_json"; else echo '{}'; fi; } |
    jq '.["exec-opts"] = ([(.["exec-opts"] // [])[] | select(startswith("native.cgroupdriver=") | not)] + ["native.cgroupdriver=systemd"])' >"$tmp" ||
    { rm -f "$tmp"; echo "bootstrap: could not write the systemd driver into $daemon_json" >&2; return 1; }
  install -d -m 755 "$(dirname "$daemon_json")"
  kept=""
  if [ -e "$daemon_json" ]; then
    cp -p "$daemon_json" "$daemon_json.prev"
    kept=", the file before is $daemon_json.prev"
  fi
  install -m 644 "$tmp" "$daemon_json"
  rm -f "$tmp"
  systemctl restart docker || { echo "bootstrap: systemctl restart docker failed" >&2; return 1; }
  echo "bootstrap: Docker uses the systemd cgroup driver now ($daemon_json$kept)"
}

# --- slice --------------------------------------------------------------------
# Three files, all from host/slice: tehas.slice copied to /etc/systemd/system,
# the udev rule under /etc/udev/rules.d, and the oneshot that rule starts.
# tehas.slice.d/override.conf is not among them: tehas reads that file and never
# writes it. Root is needed for exactly this: rootful Docker places containers
# under PID 1, so a slice of the tehas user cannot hold them. Nothing here reads
# the instance, the user's home or the network.
#
# The three pairs are one table of "<shipped> <installed>" rows, in the order
# they are written: the unit the rule names first, so one daemon-reload reads
# all three. The pre-flight loop, the write loop and check read that table, so
# a fourth shipped file is one row here and nothing else.
slice_file=$root/host/slice/tehas.slice
slice_to=${BOOTSTRAP_ETC:-/etc}/systemd/system/tehas.slice
rule_file=$root/host/slice/96-tehas-memory-online.rules
rule_to=${BOOTSTRAP_ETC:-/etc}/udev/rules.d/96-tehas-memory-online.rules
reload_file=$root/host/slice/tehas-slice-reload.service
reload_to=${BOOTSTRAP_ETC:-/etc}/systemd/system/tehas-slice-reload.service
slice_parts=("$reload_file $reload_to" "$rule_file $rule_to" "$slice_file $slice_to")

# What the system manager says of a unit: unit_show <unit> -p <property>...
# The slice and the plugin units both ask through it.
unit_show() { systemctl show "$@" 2>/dev/null; }

# The slice as systemd has it: sets slice_path and slice_max. True when it is
# loaded from a file, has a memory limit, and the file has not changed since
# systemd read it. A slice systemd made up for a name in use has no file and
# no limit; a unit left over from an older file still has both.
slice_loaded() {
  local out
  slice_path="" slice_max=""
  out=$(unit_show tehas.slice -p FragmentPath -p MemoryMax -p NeedDaemonReload) || return 1
  slice_path=$(sed -n 's/^FragmentPath=//p' <<<"$out")
  slice_max=$(sed -n 's/^MemoryMax=//p' <<<"$out")
  [ -n "$slice_path" ] && [[ $slice_max =~ ^[0-9]+$ ]] && [ "$(sed -n 's/^NeedDaemonReload=//p' <<<"$out")" = no ]
}

# Returns 0 in place, 3 when Docker cannot put a container in a slice (nothing
# was written), 1 when a step failed. Every step is checked by hand: do_root
# calls this where set -e does not reach.
slice_install() {
  local answer driver version oomd part f to all_equal
  for part in "${slice_parts[@]}"; do
    f=${part%% *}
    [ -f "$f" ] || { echo "bootstrap: $f is missing from this checkout" >&2; return 1; }
  done
  answer=$(docker info --format '{{.CgroupDriver}} {{.CgroupVersion}}' 2>/dev/null) || answer=""
  if [ "$answer" != "systemd 2" ]; then
    read -r driver version _ <<<"$answer" || true
    if [ -z "$driver" ] || [ -z "$version" ]; then
      echo "bootstrap: Docker gave no answer about its cgroup driver; the slice was not written" >&2
    else
      echo "bootstrap: Docker runs containers with the $driver cgroup driver on cgroup v$version, tehas needs systemd on v2." \
        "Set \"exec-opts\": [\"native.cgroupdriver=systemd\"] in /etc/docker/daemon.json and restart Docker; the slice was not written" >&2
    fi
    return 3
  fi
  # All three equal is what "in place" means, and an equal slice file is not
  # enough on its own: it is in force only once systemd has read it. Comparing
  # one pair only would let a run that wrote two of the three report success
  # forever after, with the rule on the host pointing at a unit that is not there.
  all_equal=yes
  for part in "${slice_parts[@]}"; do
    to=${part##* }
    if [ ! -f "$to" ] || ! cmp -s "${part%% *}" "$to"; then all_equal=no; break; fi
  done
  if [ "$all_equal" = yes ] && slice_loaded; then
    echo "bootstrap: slice part already in place"
    return 0
  fi
  # The unit the rule names is first in the table and the slice last, so one
  # daemon-reload reads all three: the manager that sees the rule has the unit to
  # start, and the slice has it beside its own file.
  for part in "${slice_parts[@]}"; do
    install -D -m 644 "${part%% *}" "${part##* }" ||
      { echo "bootstrap: could not write ${part##* }" >&2; return 1; }
  done
  systemctl daemon-reload || { echo "bootstrap: systemctl daemon-reload failed" >&2; return 1; }
  # The rule is read by udevd, not by the system manager: without this reload
  # the file sits in /etc/udev/rules.d until udevd next restarts. A host with no
  # udevadm has nothing to reload, so the line is a warning, not a failed step:
  # the slice itself is written, reloaded and started either way.
  if command -v udevadm >/dev/null 2>&1; then
    timeout 30 udevadm control --reload-rules ||
      echo "bootstrap: warning: udevadm control --reload-rules failed; memory added to the host will not reach the slice until udevd next reloads its rules" >&2
  else
    echo "bootstrap: warning: no udevadm on this host; the memory-online rule takes effect only at udevd's next restart" >&2
  fi
  systemctl start tehas.slice || { echo "bootstrap: systemctl start tehas.slice failed" >&2; return 1; }
  slice_loaded || {
    echo "bootstrap: tehas.slice has no memory limit after it was started (FragmentPath=${slice_path:-none}, MemoryMax=${slice_max:-none})" >&2
    return 1
  }
  # Information only: tehas neither uses nor needs systemd-oomd.
  oomd=inactive
  [ "$(systemctl is-active systemd-oomd 2>/dev/null || true)" != active ] || oomd=active
  # Only what the step proved: check is what reports the rule and the unit.
  echo "bootstrap: slice part done. tehas.slice is loaded from $slice_path, MemoryMax $slice_max bytes. systemd-oomd: $oomd"
}

do_slice() {
  [ "$#" = 0 ] || { echo "usage: sudo ./bootstrap.sh slice" >&2; exit 64; }
  [ "$(id -u)" = 0 ] || { echo "bootstrap: the slice part must run as root: sudo ./bootstrap.sh slice" >&2; exit 64; }
  slice_install || exit 1
}

# --- dev ----------------------------------------------------------------------
# Let other accounts on the host type "tehas dev". Three things, all small:
#   - the group tehas, and the named logins in it
#   - one sudo rule: the group may run <user>'s libexec/dev-login as <user>,
#     and nothing else. That script decides the clone from the account sudo
#     was asked by and starts the session.
#   - /usr/local/bin/tehas for everyone, and /etc/tehas/manager naming <user>
# A member of the group gets a session that holds the bot's token, as <user>
# does. It gets no Docker access and no shell as <user>. Run it again to add a
# login or after an update of the platform; "gpasswd -d <login> tehas" takes
# one out.
do_dev() {
  local user=${1:-} login home rule tmp
  local etc=${BOOTSTRAP_ETC:-/etc} bin=${BOOTSTRAP_BIN:-/usr/local/bin}
  [ -n "$user" ] || { echo "usage: sudo ./bootstrap.sh dev <user> [<login>...]" >&2; exit 64; }
  shift
  [ "$(id -u)" = 0 ] || die "the dev part must run as root: sudo ./bootstrap.sh dev $user $*"
  # Everything is checked before anything is changed. The names go into a
  # sudo rule, so only plain ones are taken.
  for login in "$user" "$@"; do
    [[ $login =~ ^[a-z_][a-z0-9_-]*$ ]] || die "not a plain account name: $login"
    id "$login" >/dev/null 2>&1 || die "no such user: $login"
  done
  for login in "$@"; do
    [ "$login" != "$user" ] || die "$user is the tehas user and has the whole command already"
  done
  home=$(getent passwd "$user" | cut -d: -f6)
  [[ $home =~ ^/[A-Za-z0-9_./-]+$ ]] || die "the home directory of $user is not a plain path: ${home:-(none)}"
  for login in sudo visudo; do
    command -v "$login" >/dev/null 2>&1 || die "$login is missing"
  done
  rule=$home/tehas/libexec/dev-login
  tmp=$(mktemp)
  cat >"$tmp" <<RULE
# Written by bootstrap.sh dev. Members of the group tehas may start a session
# of "tehas dev" as $user: this one script, and nothing else.
Defaults!$rule env_keep += "COLORTERM"
%tehas ALL=($user) NOPASSWD: $rule
RULE
  visudo -cf "$tmp" >/dev/null 2>&1 || { rm -f "$tmp"; die "visudo does not accept the rule; nothing was changed"; }

  getent group tehas >/dev/null 2>&1 || groupadd tehas
  for login in "$@"; do usermod -aG tehas "$login"; done
  install -d -m 755 "$etc/tehas" "$etc/sudoers.d"
  printf '%s\n' "$user" >"$etc/tehas/manager"
  chmod 644 "$etc/tehas/manager"
  install -m 440 "$tmp" "$etc/sudoers.d/tehas-dev"
  rm -f "$tmp"
  install -m 755 "$root/host/login/tehas" "$bin/tehas"
  echo "bootstrap: dev part done. Members of the group tehas can type: tehas dev"
  [ "$#" = 0 ] || echo "bootstrap: $* must log in again for the group to apply."
}

# --- clock --------------------------------------------------------------------
# A VM restored from a save has the wall clock of the moment it was saved.
# chrony's default ("makestep 1 3") steps the clock only in its first three
# updates after boot, so afterwards it slews the difference away, which takes
# hours, and a clock behind real time makes GitHub refuse the App's JWT. The
# hypervisor can set the clock itself, but only with the guest agent running.
# Both are root's. Nothing here is pinned: the package is what the distribution
# offers, and the drop-in is three lines of configuration.
clock_conf=${BOOTSTRAP_ETC:-/etc}/chrony/conf.d/tehas.conf

# The units that mean "this host's time service is chrony", in the order the
# probe asks them: Ubuntu's package names its unit chrony, the distributions that
# took the name from RHEL name it chronyd. A unit is asked with "systemctl
# is-active --quiet", which ends 0 when the unit is active and non-zero
# otherwise, so the answer needs no parsing.
clock_units=(chrony chronyd)

# Ask systemd whether one unit is active. Three answers kept apart, because the
# part must not guess its way past the third:
#   yes  systemd says the unit is active
#   no   systemd answered that it is not
#   ''   systemd could not be asked at all. The quiet probe prints nothing
#        itself, so three things look alike: a unit that is not active, a
#        systemctl that is not on the PATH, and a systemctl that is not an
#        ordinary program. The first ends 3, the second ends 127 with the words of
#        the shell that could not run it, and the third ends 126, so the status
#        carries the difference and the part stops on the last two.
# The part writes no drop-in on no and stops on ''.
clock_unit_active() { # <unit> -> yes | no | ''
  local rc
  # The status is the whole answer: the quiet probe prints nothing on stdout, and
  # what it prints on stderr is its own words for the unit, not a status.
  systemctl is-active --quiet "$1" >/dev/null 2>&1
  rc=$?
  # 126 is the status of the shell that could not run the file it was told to, and
  # 127 that of the shell that found no such command: a host with no systemctl to
  # ask answers the probe twice with the second. A systemctl that ended 126 or 127
  # itself reads the same way, which is what the part does for a probe it cannot
  # trust. Every other non-zero status is systemd's own answer of a unit it does
  # not have active, whatever it printed on its stderr.
  case $rc in
    0) echo yes ;;
    126 | 127) echo '' ;;
    *) echo no ;;
  esac
  return 0
}

# Which unit of clock_units systemd has active, or nothing when none has. A
# non-empty answer is always a unit of that list. Ends 1 when systemd could not
# be asked at all, which is not the same as a host that runs no chrony.
clock_active_unit() {
  local unit answer
  for unit in "${clock_units[@]}"; do
    answer=$(clock_unit_active "$unit")
    [ "$answer" = yes ] && { echo "$unit"; return 0; }
    [ -n "$answer" ] || return 1
  done
  echo ''
}

do_clock() {
  local virtual machine agent ntpd_unit rc=0
  virtual=""
  machine=""
  agent=none
  [ "$#" = 0 ] || { echo "usage: sudo ./bootstrap.sh clock" >&2; exit 64; }
  [ "$(id -u)" = 0 ] || die "the clock part must run as root: sudo ./bootstrap.sh clock"
  supported
  # The time service systemd runs, read from the unit it has active. timedatectl's
  # NTP property is the switch that turns time synchronisation on or off: it
  # answers yes or no and never a unit name, so it cannot single chrony out.
  # No unit active is an answer and writes nothing; not being able to ask systemd
  # at all is no answer, and the part stops rather than say "done".
  ntpd_unit=$(clock_active_unit) ||
    die "could not ask systemd whether chrony or chronyd is active: nothing was written"
  # systemd-detect-virt ends 1 on bare metal, where it prints nothing; that is
  # an answer, not a failure of this part. A host that is not a VM has no
  # hypervisor to set its clock, so the agent is not installed and the step of
  # the drop-in is all this part can do for it.
  virtual=$(systemd-detect-virt --vm 2>/dev/null) || virtual=""
  machine=${virtual:-bare metal}
  if [ -n "$virtual" ]; then
    export DEBIAN_FRONTEND=noninteractive
    again "the package lists" apt-get update -qq || die "apt-get update failed; nothing was installed"
    again qemu-guest-agent apt-get install -y -qq qemu-guest-agent || die "could not install qemu-guest-agent"
    # The unit is what a person looks at with systemctl, so the status line names
    # it: "none" is this part's own word for a host that is no VM and was never
    # asked for the agent. A unit that will not start is a failure of the part.
    if systemctl enable --now qemu-guest-agent; then
      agent=enabled
    else
      echo "bootstrap: systemctl enable --now qemu-guest-agent failed" >&2
      agent="not enabled"
      rc=1
    fi
  fi
  if [ -z "$ntpd_unit" ]; then
    echo "bootstrap: clock part done. qemu-guest-agent: $agent on $machine. No drop-in was written: neither chrony nor chronyd is active, so the time service is not chrony"
    return "$rc"
  fi
  # Three separate steps, each checked: the directory made at 755, the three
  # lines written to it, and its mode set to 644 after them. The mode matters:
  # a redirect of root's umask on Ubuntu leaves the file 664, and a file a
  # daemon reads should not be group-writable. A failure of any step names the
  # file, and nothing else under /etc is touched.
  install -d -m 755 "${clock_conf%/*}" || die "could not make ${clock_conf%/*}"
  # -1: step whenever the offset is over a second, at any point after boot.
  # The file of an earlier run is kept beside the new one, and the part stops if
  # it cannot be: the manual says the old drop-in is kept, so writing over it
  # after a failed copy would lose the host's own configuration with nothing kept.
  if [ -e "$clock_conf" ] && ! cp -p "$clock_conf" "$clock_conf.prev"; then
    die "could not keep $clock_conf as $clock_conf.prev: $clock_conf was left as it is"
  fi
  {
    echo '# Written by bootstrap.sh clock. A restored VM starts with the clock'
    echo '# of the moment it was saved; stepping is the only way back within seconds.'
    echo 'makestep 1 -1'
  } >"$clock_conf" || die "could not write $clock_conf"
  chmod 644 "$clock_conf" || die "could not set the mode of $clock_conf"
  if systemctl restart chrony; then
    echo "bootstrap: clock part done. qemu-guest-agent: $agent on $machine. $clock_conf has makestep 1 -1, chrony restarted"
  else
    echo "bootstrap: clock part done, with a failure. qemu-guest-agent: $agent on $machine. $clock_conf has makestep 1 -1, but chrony did not restart: the step applies at its next start" >&2
    rc=1
  fi
  return "$rc"
}

# --- plugins ------------------------------------------------------------------
# The system users and units that run plugins for an instance, apart from the
# login user (plugin spec 10.5). Every name is tehas-<role>-<id>: the role is
# ad (the adapter host) or op (the operator), and <id> is the first 8 hex
# digits of the sha256 of the instance directory's path, taken the first time
# this sees the instance and kept in /etc/tehas/instances/<id>, a root-owned
# file that holds the path. The record is what counts from then on: an id is
# found by its path there, never by hashing again. For each instance:
#   - the group tehas-<id>, which the login user joins; it owns the socket
#     directory, so only that user's programs can open the adapter host's
#     sockets
#   - the system users tehas-ad-<id> and tehas-op-<id>, each with a group of
#     its own name, no home and no shell
#   - /var/lib/tehas/<id>, root's, with: view (the login user's, group
#     tehas-op-<id>, 2750: setgid, so what the login user writes there takes
#     the operator's group; the views the operator reads), sock (the adapter
#     host's, group tehas-<id>, 2750), fetch (root's, group tehas-<id>, 0770:
#     the login user writes, the fetch-only run reads), staged (the adapter
#     host's, group tehas-<id>, 0750), mcp (the adapter host's, group
#     tehas-<id>, 2711: it holds the one socket the MCP server's
#     container is given, read only, and no other), op (the operator's
#     own, 0700) and door (root's, group tehas-<id>, 0751: the operator's
#     socket, which systemd makes; root's, so no plugin user can put
#     another in its place, and open to pass through, since the operator
#     reads its socket file's group)
#   - the units tehas-ad-<id>.service, tehas-af-<id>.service and its timer,
#     and tehas-op-<id>.service and its socket, from host/plugins, in
#     /etc/systemd/system, and beside each of the three services the drop in
#     <unit>.d/zzzz-tehas.conf. Images built with distrobuilder write a drop
#     in of their own for every service at each start of a system container,
#     which sets some of what a unit names: LoadCredential=, PrivateNetwork=,
#     NoNewPrivileges=, ProtectProc=, ProtectKernelTunables= and
#     ProtectControlGroups=. This drop in says the unit's own lines of those
#     again, in a name that sorts after the image's, so each service keeps
#     its fences and the adapter host its credentials directory. It is
#     written everywhere, not only in a container: on a plain host it says
#     what the unit says
#   - /etc/sudoers.d/tehas-<id>: the login user may start, stop and restart
#     the adapter host and the operator, and start the fetch-only run, as one
#     full literal command each, and nothing else
#   - for each of the login user's callers of the adapter host, a drop in
#     ~/.config/systemd/user/<unit>.d/tehas-adapter.conf that names the socket
#     directory, written as the login user
# Everything is worked out and checked before the first change: the names of
# every recorded instance, every entry that already exists, and every parent
# of the view root and of the programs' directory. It writes nothing until all
# of it passes, and stops naming the entry that failed. Run again, it changes
# nothing, but for what it mends: a directory of the instance not at its mode
# is set back to it, so a view left at 0750 by an earlier release becomes
# 2750. Root reads nothing of the login user's but the name of its
# instance directory and its drop ins, and reads and writes those as the
# login user, so a link the user planted reaches only what it could itself.
plugin_etc=${BOOTSTRAP_ETC:-/etc}
plugin_records=$plugin_etc/tehas/instances
plugin_units=$plugin_etc/systemd/system
plugin_sudoers=$plugin_etc/sudoers.d
plugin_var=${BOOTSTRAP_VAR:-/var/lib}/tehas
plugin_templates=$root/host/plugins
# Where a process is read for the proof of the services; a test names its own
# tree.
plugin_proc=${BOOTSTRAP_PROC:-/proc}
plugin_unit_names=(ad.service af.service af.timer op.service op.socket)
# Where the unit <name> of the instance <id> goes: ad.service is tehas-ad-<id>.service.
plugin_unit_path() { echo "$plugin_units/tehas-${1%%.*}-$2.${1#*.}"; }
plugin_roles=(ad op)
# The login user's units that call the adapter host, and where each one's drop in goes.
plugin_callers=(tehas-dispatch.service tehas-cycle@.service tehas-mcp.service tehas-plugin-gate.service)
plugin_dropin() { echo "$1/.config/systemd/user/$2.d/tehas-adapter.conf"; } # <home> <unit>
plug_id=""
# The instance's repository, as --repo gives it: what the adapter host's unit
# carries as TEHAS_REPO. Without --repo, the one the installed unit carries.
plug_repo="" plug_repo_why=""
# The instance's cap on a component ask, as --component-max gives it: what
# the door's unit carries as TEHAS_PLUGIN_COMPONENT_MAX, so the door reads
# asks at the bound the poll writes them with. Without the option, the one
# the installed unit carries; with no unit line either, the default of the
# setting, 33554432.
plug_cap="" plug_cap_given=0
# Whether the run is the installer's root part. It may meet a host that has
# an instance and no adapter host unit to read a repository from, and its own
# --repo names the place of the releases, not the instance's: with no
# upstream option and no known repository it goes on, and plugin_apply leaves
# the unit and the callers' drop ins out. plug_no_ad says it so.
plug_root=0 plug_no_ad=0
# The move --move asks for, made only once the whole plan holds.
plug_move_id="" plug_move_path=""

# A path that goes into a unit, a record and a sudo rule as it is: absolute,
# and made of letters, digits, dot, dash, underscore and slash alone, with no
# empty, dot or dot-dot part. A newline, a space, a colon, a comma, a percent
# sign or a backslash is refused.
plain_path() {
  [[ $1 =~ ^(/[A-Za-z0-9_.-]+)+$ ]] || return 1
  case "$1/" in */./* | */../*) return 1 ;; esac
}

# A repository as the adapter host and the instance's settings take
# TEHAS_REPO: owner/name, one slash, each side one or more ASCII letters,
# digits, dots, dashes and underscores. That is every character GitHub allows
# in an owner or a repository name, and none a unit line reads as more than
# itself: no space, newline, quote, backslash, dollar sign, percent sign,
# semicolon or second slash. The letters are named one by one: a range such
# as A-Z takes a letter like ä too in a locale such as en_US.UTF-8.
repo_shaped() {
  local w='[0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_.-]+'
  [[ $1 =~ ^$w/$w$ ]]
}

# The adapter host's upstream: its address, its pins and the sources of the
# client certificate and its key, from the four options or kept from the
# installed unit. An empty address is no upstream. up_opts lists the options
# given. The forms and reasons are the settings rules upstream, spki-pins and
# path (console/core/src/settings/rules.rs): bootstrap runs before any of
# tehas is built, so it holds them itself. None of them admits a newline,
# quote, backslash, $ or %, so a value is a unit line as it is.
plug_up="" plug_up_spki="" plug_up_cert="" plug_up_key="" up_opts=""
up_usage="[--upstream direct | --upstream <https url> --upstream-spki \"<pin>[ <pin>]\" --upstream-cert <path> --upstream-cert-key <path>]"
up_why="expected direct, or an https address of a lower case host name and an optional port, with nothing after them and no IP address"

upstream_shaped() { # <url>
  local l=0123456789abcdefghijklmnopqrstuvwxyz host last
  local w="[$l]([$l-]{0,61}[$l])?"
  [[ $1 =~ ^https://([^:]*)(:([1-9][0-9]{0,4}))?$ ]] || return 1
  host=${BASH_REMATCH[1]} last=${host##*.}
  [ "${BASH_REMATCH[3]:-1}" -le 65535 ] && [ "${#host}" -le 253 ] && [[ $host =~ ^($w\.)*$w$ ]] &&
    ! [[ $last =~ ^([0123456789]+|0x[0123456789abcdef]*)$ ]]
}
pins_shaped() { # <pins>
  local h='[0123456789abcdef]{64}'
  [[ $1 =~ ^($h)( ($h))?$ ]] && [ "${BASH_REMATCH[1]}" != "${BASH_REMATCH[3]}" ]
}
cred_path_shaped() { # <path>
  [[ $1 =~ ^(/[0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_.-]+)+$ ]] && [[ $1 != *..* ]]
}

# Takes one of the four options; false when it was given before.
upstream_opt() { # <option> <value>
  case "$up_opts " in *" $1 "*) return 1 ;; esac
  up_opts+=" $1"
  case $1 in
    --upstream) plug_up=$2 ;; --upstream-spki) plug_up_spki=$2 ;;
    --upstream-cert) plug_up_cert=$2 ;; *) plug_up_key=$2 ;;
  esac
}

up_stop() { echo "bootstrap: ${*:2}; nothing was changed" >&2; exit "$1"; }

# The options given, held to their forms and to the set they make: direct
# alone, or an address with its pins and both sources. Exits 64 otherwise.
upstream_given() {
  local o p
  [ -n "$up_opts" ] || return 0
  [[ "$up_opts " == *" --upstream "* ]] ||
    up_stop 64 "--upstream-spki, --upstream-cert and --upstream-cert-key go with --upstream <https address>"
  if [ "$plug_up" = direct ]; then
    [ "$up_opts" = " --upstream" ] || up_stop 64 "--upstream direct takes out the upstream and takes no other upstream option"
    plug_up=""
    return 0
  fi
  upstream_shaped "$plug_up" || up_stop 64 "--upstream takes $(printf %q "$plug_up"): $up_why"
  for o in --upstream-spki --upstream-cert --upstream-cert-key; do
    [[ "$up_opts " == *" $o "* ]] || up_stop 64 "--upstream $plug_up needs --upstream-spki, --upstream-cert and --upstream-cert-key"
  done
  pins_shaped "$plug_up_spki" ||
    up_stop 64 "--upstream-spki takes $(printf %q "$plug_up_spki"): expected one or two different sha256 pins of the upstream's server key, 64 lower case hex characters each, separated by one space"
  for o in --upstream-cert --upstream-cert-key; do
    p=$plug_up_cert && [ "$o" = --upstream-cert ] || p=$plug_up_key
    cred_path_shaped "$p" ||
      up_stop 64 "$o takes an absolute path of ASCII letters, digits, dots, dashes and underscores, with no .. and no empty part: expected an absolute path, not $(printf %q "$p")"
  done
}

# The sources of the credentials, as root and systemd's LoadCredential= read
# them: each must end at a regular file root can read. Every link met on the
# way, every directory the path passes through, from / down, and the file it
# ends at must be root's, and no directory or file may be written by its
# group or others; the key's file has no bit for its group or others at all.
# Only the path is looked at; nothing reads the files. Exits 78 naming the
# path and what failed.
upstream_sources() {
  local o p f t ps ou om
  [ -n "$plug_up" ] || return 0
  for o in --upstream-cert --upstream-cert-key; do
    f=$plug_up_cert && [ "$o" = --upstream-cert ] || f=$plug_up_key
    t=$(realpath -e -- "$f" 2>/dev/null) || up_stop 78 "$o $f is not there"
    [ -f "$t" ] || up_stop 78 "$o $f is not a regular file"
    [ -r "$t" ] || up_stop 78 "$o $f: root cannot read it"
    ps=$(path_walk "$f") || up_stop 78 "$o $f: more than 40 links on the way"
    while read -r p; do
      read -r ou _ om <<<"$(owner_of "$p")"
      [ "$ou" = 0 ] || up_stop 78 "$o $f: $p is not root's"
      [ -L "$p" ] || (((8#$om & 8#022) == 0)) || up_stop 78 "$o $f: $p is writable by its group or others"
    done <<<"$ps"
    read -r _ _ om <<<"$(owner_of "$t")"
    [ "$o" = --upstream-cert ] || (((8#$om & 8#077) == 0)) ||
      up_stop 78 "$o $f: $t has mode $om; the key must be 0600 or stricter, for root alone"
  done
}

# The upstream the installed adapter host unit of <id> carries, for a run
# that names none: no unit and no drop in, no upstream. The unit is read only
# as the repository is, and only its two Environment lines as plugin_unit_text
# renders them; the two LoadCredential= sources are read from the drop in
# bootstrap.sh wrote beside the unit, never from the unit, so the two can
# never disagree. Each value is held to its form; otherwise the run stops.
plugin_unit_upstream() { # <id>
  local f d e lines=() creds=() fix
  f=$(plugin_unit_path ad.service "$1")
  d=$(plugin_unit_dropin_path ad "$1")
  fix="run sudo ./bootstrap.sh plugins <user> with --upstream and the instance's upstream settings, or --upstream direct; nothing was changed"
  for e in "$f" "$d"; do
    [ -e "$e" ] || [ -L "$e" ] || continue
    if [ ! -f "$e" ] || ! root_only "$e"; then
      die "$e is not a regular file of root's that no one else writes, so its upstream is not kept: $fix"
    fi
  done
  mapfile -t lines < <(grep -E '^Environment="?TEHAS_ADAPTER_UPSTREAM' -- "$f" 2>/dev/null)
  mapfile -t creds < <(grep -E '^LoadCredential=' -- "$d" 2>/dev/null)
  [ "${#lines[@]}" != 0 ] || [ "${#creds[@]}" != 0 ] || return 0
  if ! { [ "${#lines[@]}" = 2 ] && [ "${#creds[@]}" = 2 ] &&
    [[ ${lines[0]} =~ ^Environment=TEHAS_ADAPTER_UPSTREAM=(.*)$ ]] && plug_up=${BASH_REMATCH[1]} &&
    [[ ${lines[1]} =~ ^Environment=\"TEHAS_ADAPTER_UPSTREAM_SPKI=(.*)\"$ ]] && plug_up_spki=${BASH_REMATCH[1]} &&
    [[ ${creds[0]} =~ ^LoadCredential=upstream-cert:(.*)$ ]] && plug_up_cert=${BASH_REMATCH[1]} &&
    [[ ${creds[1]} =~ ^LoadCredential=upstream-key:(.*)$ ]] && plug_up_key=${BASH_REMATCH[1]} &&
    upstream_shaped "$plug_up" && pins_shaped "$plug_up_spki" && cred_path_shaped "$plug_up_cert" && cred_path_shaped "$plug_up_key"; }; then
    die "$f and $d do not carry the four upstream lines bootstrap.sh writes, so its upstream is not kept: $fix"
  fi
}

# The cap on a component ask, in bytes: a whole number of mebibytes from
# 1 MiB to 64 MiB. The form is the settings rule ComponentMax
# (console/core/src/settings/rules.rs): digits alone, no sign and no
# leading zero, so a rendered unit line holds the number and nothing else.
plug_cap_shaped() { # <bytes>
  [[ $1 =~ ^[1-9][0-9]*$ ]] && (($1 >= 1048576 && $1 <= 67108864 && $1 % 1048576 == 0))
}

# Takes the cap --component-max gives, refused before anything is read or
# written when it names no cap.
plugin_cap() { # <bytes>
  plug_cap_shaped "$1" ||
    die "--component-max takes $(printf %q "$1"): expected a whole number of bytes that is a whole number of mebibytes, from 1 MiB to 64 MiB; nothing was changed"
  plug_cap=$1
  plug_cap_given=1
}

# The cap the installed door unit of <id> carries, for a run that names
# none, as the upstream and the repository are kept. A unit of no line yet
# is one of before the cap: the default of the setting stands.
plugin_unit_cap() { # <id>
  local f line n=0
  f=$(plugin_unit_path op.service "$1")
  [ -e "$f" ] || [ -L "$f" ] || return 0
  if [ ! -f "$f" ] || ! root_only "$f"; then
    die "$f is not a regular file of root's that no one else writes, so its cap is not kept: run sudo ./bootstrap.sh plugins <user> with --component-max; nothing was changed"
  fi
  while IFS= read -r line; do
    case $line in
      Environment=TEHAS_PLUGIN_COMPONENT_MAX=*)
        line=${line##*=}
        n=$((n + 1))
        plug_cap_shaped "$line" ||
          die "$f does not carry a component cap of the form bootstrap.sh writes: run sudo ./bootstrap.sh plugins <user> with --component-max; nothing was changed"
        plug_cap=$line ;;
    esac
  done <"$f"
  [ "$n" -le 1 ] || die "$f names the component cap twice, so its cap is not kept: nothing was changed"
}

# Takes the repository --repo gives, refused before anything is read or
# written when it is not owner/name.
plugin_repo() { # <owner/name>
  repo_shaped "$1" ||
    die "--repo takes owner/name, of ASCII letters, digits, dots, dashes and underscores, not $(printf %q "$1"); nothing was changed"
  plug_repo=$1
}

# The repository the installed adapter host unit of <id> carries, into
# plug_repo, for a run that names none. It is read only from a regular file of
# root's that no other account can write, from its one TEHAS_REPO line as
# plugin_unit_text renders it, and held to owner/name as --repo is. Otherwise
# plug_repo stays empty, and plug_repo_why says why.
plugin_unit_repo() { # <id>
  local f ou om line
  f=$(plugin_unit_path ad.service "$1")
  plug_repo_why="there is no adapter host unit $f to take it from"
  [ -f "$f" ] && [ ! -L "$f" ] || return 0
  read -r ou _ om <<<"$(owner_of "$f")"
  plug_repo_why="$f is not root's"
  [ "$ou" = 0 ] || return 0
  plug_repo_why="$f is writable by its group or others"
  (((8#$om & 8#022) == 0)) || return 0
  plug_repo_why="$f does not carry one Environment=TEHAS_REPO= line"
  line=$(grep '^Environment=TEHAS_REPO=' -- "$f") && [ "$(wc -l <<<"$line")" = 1 ] || return 0
  plug_repo_why="the TEHAS_REPO of $f is not owner/name"
  repo_shaped "${line#Environment=TEHAS_REPO=}" || return 0
  plug_repo=${line#Environment=TEHAS_REPO=}
}

plugin_id_of() { printf '%s' "$1" | sha256sum | cut -c1-8; }

# The fields of an account or a group, or nothing when there is none.
passwd_of() { getent passwd "$1" 2>/dev/null || true; }
group_of() { getent group "$1" 2>/dev/null || true; }

# "<uid> <gid> <octal mode>" of a path, or nothing when it is not there.
owner_of() { [ -e "$1" ] || [ -L "$1" ] || return 0; stat -c '%u %g %a' -- "$1"; }

# Reads every record into rec_ids and rec_paths. Stops on a record that is not
# one plain path under an 8-hex name, or on two records of one path.
plugin_read_records() {
  local f name path
  rec_ids=()
  rec_paths=()
  [ -d "$plugin_records" ] || return 0
  for f in "$plugin_records"/*; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    name=${f##*/}
    if ! [[ $name =~ ^[0-9a-f]{8}$ ]] || [ ! -f "$f" ] || [ -L "$f" ]; then
      die "$f is not a record of an instance; nothing was changed"
    fi
    path=$(cat -- "$f")
    if [ "$(wc -l <"$f")" != 1 ] || ! plain_path "$path"; then
      die "the record $f does not hold one plain path; nothing was changed"
    fi
    case " ${rec_paths[*]-} " in
      *" $path "*) die "two records name $path; nothing was changed" ;;
    esac
    rec_ids+=("$name")
    rec_paths+=("$path")
  done
}

# Runs <script> with <args> as <user> under root's time limit, and prints its
# output once it has ended. The output goes to a file of root's, not to a pipe,
# so a process the user leaves behind cannot hold root. The end line comes only
# when the script's last status is 0; otherwise sh exits with that status, and
# a run with no end line failed.
plugin_as() { # <user> <script> [<arg>...]
  local tmp out rc=0
  tmp=$(mktemp) || return 1
  timeout -k 5 10 runuser -u "$1" -- sh -c "$2
r=\$?; [ \$r = 0 ] || exit \$r; echo; echo plugin_as_end" sh "${@:3}" </dev/null >"$tmp" 2>/dev/null || rc=$?
  out=$(head -c 65536 -- "$tmp")
  rm -f -- "$tmp"
  [ "$out" != "${out%$'\n'plugin_as_end}" ] || [ "$rc" != 0 ] || rc=1
  printf '%s' "${out%$'\n'plugin_as_end}"
  return "$rc"
}

# The instance directory of <user>, as its own settings name it: the first
# line of the pointer ~/.config/tehas/instance-dir, spaces and tabs around it
# trimmed as the settings trim them, or ~/.config/tehas. The pointer is read as
# that user, only when it is a regular file, at most 4097 bytes of it and
# within 10 seconds, so a link, a FIFO or a huge file cannot stall root.
plugin_instance_of() { # <user> <home>
  local pointer=$2/.config/tehas/instance-dir dir="" rc=0
  # shellcheck disable=SC2016  # expanded by the shell the user runs
  dir=$(plugin_as "$1" 'if [ -e "$1" ] || [ -L "$1" ]; then [ -f "$1" ] || exit 3; head -c 4097 -- "$1"; fi' "$pointer") || rc=$?
  case $rc in
    0) ;;
    3) die "$pointer is not a regular file; nothing was changed" ;;
    *) die "could not read $pointer as $1; nothing was changed" ;;
  esac
  dir=${dir%%$'\n'*}
  [ "${#dir}" -le 4096 ] || die "the first line of $pointer is longer than 4096 bytes; nothing was changed"
  dir=${dir#"${dir%%[![:blank:]]*}"}
  dir=${dir%"${dir##*[![:blank:]]}"}
  # One slash at the end names the same directory, and its record has none.
  dir=${dir%/}
  printf '%s\n' "${dir:-$2/.config/tehas}"
}

# Whether an account other than root may change <path>: not root's, or a group
# or other accounts may write it. A link is refused too: whoever can change a
# link can change what it names.
root_only() { # <path>
  local o ou om
  [ ! -L "$1" ] || return 1
  o=$(owner_of "$1")
  [ -z "$o" ] && return 0
  read -r ou _ om <<<"$o"
  [ "$ou" = 0 ] && (((8#$om & 8#022) == 0))
}

# Whether the plugin users could change <path>: it must be root's or the
# login user's, others may not write it, and a group may write it only when
# that group is root's or the login user's own.
login_only() { # <path> <login uid> <login gid>
  local o ou og om
  [ ! -L "$1" ] || return 1
  o=$(owner_of "$1")
  [ -z "$o" ] && return 0
  read -r ou og om <<<"$o"
  [ "$ou" = 0 ] || [ "$ou" = "$2" ] || return 1
  (((8#$om & 8#002) == 0)) || return 1
  (((8#$om & 8#020) == 0)) || [ "$og" = 0 ] || [ "$og" = "$3" ]
}

# Every path the kernel looks at to open the absolute <path>, one part at a
# time as namei does: /, then each part, a link followed where it is met, a
# relative one from the directory that holds it. Fails past 40 links.
path_walk() { # <path>
  local dir="" rest=$1 part l hops=0
  printf '/\n'
  while [ -n "$rest" ]; do
    part=${rest%%/*}
    rest=${rest#"$part"}
    rest=${rest#/}
    case $part in
      "" | .) continue ;;
      ..) dir=${dir%/*} && continue ;;
    esac
    printf '%s\n' "$dir/$part"
    if [ -L "$dir/$part" ]; then
      hops=$((hops + 1))
      [ "$hops" -le 40 ] || return 1
      l=$(readlink -- "$dir/$part") || return 1
      [[ $l != /* ]] || dir=""
      rest=$l/$rest
    else
      dir=$dir/$part
    fi
  done
}

# Every directory from <path> up to /, the path itself first.
up_to_root() {
  local p=$1
  while [ -n "$p" ]; do
    printf '%s\n' "$p"
    p=${p%/*}
  done
  printf '/\n'
}

# The text of one unit for the instance, from its template. The adapter
# host's units take the login uid: their unit hides the instance directory
# the host could otherwise read it from, so the render is where the host
# learns who its callers are. Its own unit takes the repository the same way.
plugin_unit_text() { # <template> <id> <instance> <login> <home> <login uid> <owner/name>
  # ProtectHome= empties /home and /root; a home elsewhere gets a tmpfs of its own.
  local tmpfs="/^@HOMETMPFS@\$/d" up="/^@UPSTREAM@\$/d"
  case "$6" in '' | *[!0-9]*) die "not a login uid: $6; nothing was changed" ;; esac
  repo_shaped "$7" || die "not a repository of the shape owner/name: $(printf %q "$7"); nothing was changed"
  case "$5" in /home/* | /root | /root/*) ;; *) tmpfs="s|^@HOMETMPFS@\$|TemporaryFileSystem=$5:ro|" ;; esac
  if [ -n "${plug_up:-}" ]; then
    if ! { upstream_shaped "$plug_up" && pins_shaped "$plug_up_spki" && cred_path_shaped "$plug_up_cert" && cred_path_shaped "$plug_up_key"; }; then
      die "an upstream value is out of its form; nothing was changed"
    fi
    up="s|^@UPSTREAM@\$|Environment=TEHAS_ADAPTER_UPSTREAM=$plug_up\\nEnvironment=\"TEHAS_ADAPTER_UPSTREAM_SPKI=$plug_up_spki\"\\nLoadCredential=upstream-cert:$plug_up_cert\\nLoadCredential=upstream-key:$plug_up_key|"
  else
    # A direct factory's unit denies the refused ranges: the same the
    # adapter host itself refuses before any socket opens, so even a
    # host that reads wrong reaches none of its own network's addresses,
    # no metadata address and no translated or multicast one. The generic
    # lint refuses a private address written out in a platform file, so
    # each prefix is made from its numbers and nothing writes one.
    local deny_ranges
    deny_ranges="$(printf '%d.%d.%d.%d/%d' 127 0 0 0 8) ::1/128"
    deny_ranges+=" $(printf '%d.%d.%d.%d/%d' 169 254 0 0 16) fe80::/10"
    deny_ranges+=" $(printf '%d.%d.%d.%d/%d' 10 0 0 0 8) $(printf '%d.%d.%d.%d/%d' 172 16 0 0 12)"
    deny_ranges+=" $(printf '%d.%d.%d.%d/%d' 192 168 0 0 16) $(printf '%d.%d.%d.%d/%d' 100 64 0 0 10)"
    deny_ranges+=" $(printf '%d.%d.%d.%d/%d' 224 0 0 0 4) ff00::/8"
    deny_ranges+=' ::ffff:0:0/96 ::ffff:0:0:0/96'
    up="s|^@UPSTREAM@\$|IPAddressDeny=$deny_ranges|"
  fi
  sed -e "s|@ID@|$2|g" -e "s|@INSTANCE@|$3|g" -e "s|@LOGIN@|$4|g" -e "s|@HOME@|$5|g" \
    -e "s|@UID@|$6|g" -e "s|@REPO@|$7|g" -e "s|@VAR@|$plugin_var/$2|g" \
    -e "s|@COMPONENT_MAX@|${plug_cap:-33554432}|g" -e "$tmpfs" -e "$up" "$1"
}

# The drop in of one of the three services, written beside its unit wherever
# the unit goes. A system container image writes a drop in for every service
# that sets the unit's LoadCredential= and some of its fences, in a privileged
# container more of them; the name sorts after it, so these lines win. They are
# the unit's own [Service] lines, read from the unit just written: all but the
# ones that say what runs, as whom and how much of the host it may take, so a
# fence a unit gains is in its drop in with no word here. On a plain host they
# say what the unit already says.
#
# With `less`, for a container that refuses systemd the mounts of the rest: the
# lines the adapter host's drop in had in 2.2, so no container gives it less
# than then. The second line says so, for a person and for `tehas adapter
# check`. No run keeps such a file: each writes the whole one and tries it.
plugin_services=(ad op af)
plugin_no_fence='^(Type|User|Group|SupplementaryGroups|ExecStart|Standard(Input|Output|Error)|Environment|Restart|RestartPreventExitStatus|Timeout(Start|Stop)Sec|MemoryMax|CPUQuota)='
plugin_less="# This container refused the mounts of the unit's other lines: each run of bootstrap.sh plugins tries them all again."
plugin_unit_dropin_path() { echo "$plugin_units/tehas-$1-$2.service.d/zzzz-tehas.conf"; } # <role> <id>
plugin_unit_dropin_text() { # <role> <id> <instance> [less]
  local keep=.
  echo "$(plugin_mark "$2")($3). Run it again to change this file: an edit here is lost."
  [ -z "${4:-}" ] || { keep='^(LoadCredential|NoNewPrivileges|ProtectProc|ProtectKernelTunables|ProtectControlGroups)='; echo "$plugin_less"; }
  echo "[Service]"
  sed -n '/^\[Service\]$/,/^\[Install\]$/p' -- "$(plugin_unit_path "$1.service" "$2")" | grep -E '^[A-Za-z]+=' | grep -vE "$plugin_no_fence" | grep -E "$keep"
}

plugin_rule_text() { # <id> <login> <instance>
  local id=$1 verb unit
  echo "# Written by bootstrap.sh for the instance $id ($3). Run it again to change this file: an edit here is lost."
  echo "# $2 may start, stop and restart the plugin units of the instance, and nothing else."
  for unit in ad-start ad-stop ad-restart op-start op-stop op-restart af-start; do
    verb=${unit#*-}
    echo "$2 ALL=(root) NOPASSWD: /usr/bin/systemctl $verb tehas-${unit%-*}-$id.service"
  done
}

# The first line of every file this writes for the instance <id>.
plugin_mark() { echo "# Written by bootstrap.sh for the instance $1 "; }
plugin_marked() { # <file> <id>
  local first
  IFS= read -r first <"$1" || true
  [[ $first == "$(plugin_mark "$2")"* ]]
}

# The socket directory of <id>, named in one place: the drop ins and the
# login user's file both carry this path.
plugin_sock_dir() { echo "$plugin_var/$1/sock"; } # <id>

# A drop in names the socket directory the adapter host's unit binds in.
plugin_dropin_text() { # <id> <instance>
  echo "$(plugin_mark "$1")($2). Run it again to change this file: an edit here is lost."
  printf '%s\n' "[Service]" "Environment=TEHAS_ADAPTER_SOCK_DIR=$(plugin_sock_dir "$1")"
}

# The file of the login user that carries the socket directory to their
# commands: host/env.sh exports from it, as it does from the credential
# file, so a person's command reaches the adapter host the way the
# instance's units do. bootstrap.sh writes it beside it, marked like the
# drop ins, written with them and removed with them.
plugin_login_file() { echo "$1/.config/tehas/adapter-sock.env"; } # <home>
plugin_login_text() { # <id> <instance>
  echo "$(plugin_mark "$1")($2). Run bootstrap.sh again to change this file: an edit here is lost."
  printf '%s\n' "TEHAS_ADAPTER_SOCK_DIR=$(plugin_sock_dir "$1")"
}

# The members of the group of <id> other than <user>, one a line.
plugin_others() { # <id> <user>
  local m=() o
  IFS=, read -ra m <<<"$(group_of "tehas-$1" | cut -d: -f4)"
  for o in "${m[@]}"; do [ -z "$o" ] || [ "$o" = "$2" ] || printf '%s\n' "$o"; done
}

# Checks the drop ins under <home>, as <user>: each is not there, or is a
# regular file that bootstrap wrote, for any instance, since the user's
# instance may change, with no <file>.new that is not a regular file. Where
# each goes, the user must be able to write.
plugin_dropins_check() { # <user> <home>
  local user=$1 u files=() out line f i=0 mark re='^[0-9a-f]{8} ' script
  for u in "${plugin_callers[@]}"; do files+=("$(plugin_dropin "$2" "$u")"); done
  files+=("$(plugin_login_file "$2")")
  mark=$(plugin_mark 0)
  mark=${mark%0 }
  script=$(
    cat <<'EOF'
for f; do
  p=${f%/*}
  while [ -n "$p" ] && [ ! -e "$p" ] && [ ! -L "$p" ]; do p=${p%/*}; done
  if [ -L "$f" ] || { [ -e "$f" ] && [ ! -f "$f" ]; }; then echo "!"
  elif [ -L "$f.new" ] || { [ -e "$f.new" ] && [ ! -f "$f.new" ]; }; then echo "n"
  elif [ ! -d "$p" ] || [ ! -w "$p" ] || [ ! -x "$p" ]; then echo "?"
  elif [ -f "$f" ]; then printf "= "; head -c 4097 -- "$f" | head -n 1 | tr -d "\n"; echo
  else echo "-"; fi
done
EOF
  )
  out=$(plugin_as "$user" "$script" "${files[@]}") ||
    die "could not read the drop ins of $user as $user; nothing was changed"
  while IFS= read -r line; do
    f=${files[i]}
    i=$((i + 1))
    case $line in
      -) ;;
      n) die "$f.new is there and is not a regular file; nothing was changed" ;;
      "?") die "$user cannot write $f: a link or a directory not $user's is on its way, and root writes it only as $user; nothing was changed" ;;
      "= $mark"*) [[ ${line#"= $mark"} =~ $re ]] || die "$f is there and was not written by bootstrap.sh; nothing was changed" ;;
      *) die "$f is there and was not written by bootstrap.sh; nothing was changed" ;;
    esac
  done <<<"$out"
  [ "$i" = "${#files[@]}" ] || die "could not read the drop ins of $user as $user; nothing was changed"
}

# Writes the drop ins of <user> as that user, 0644 in directories of 0755,
# each only when its text differs, put in place by one rename. A file there
# that bootstrap did not write, as one made since the plan, is not written.
plugin_dropins_write() { # <user>
  local user=$1 u files=() script mark out
  for u in "${plugin_callers[@]}"; do files+=("$(plugin_dropin "$plug_home" "$u")"); done
  files+=("$(plugin_login_file "$plug_home")")
  mark=$(plugin_mark 0)
  mark=${mark%0 }
  script=$(
    cat <<'EOF'
umask 022
t=$1
lt=$2
g=$3
shift 3
n=$#
i=0
for f; do
  i=$((i + 1))
  # The last file is the login user's, written from its own text.
  if [ "$i" = "$n" ]; then text=$lt; else text=$t; fi
  printf "%s\n" "$text" | cmp -s - "$f" 2>/dev/null && continue
  if [ -e "$f" ] || [ -L "$f" ]; then
    [ -f "$f" ] && [ ! -L "$f" ] || { echo "$f"; exit 3; }
    case $(head -c 4097 -- "$f" | head -n 1) in
      "$g"[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]" "*) ;;
      *) echo "$f"; exit 3 ;;
    esac
  fi
  mkdir -p -- "${f%/*}" && printf "%s\n" "$text" >"$f.new" && mv -f -- "$f.new" "$f" || exit 1
done
EOF
  )
  out=$(plugin_as "$user" "$script" "$(plugin_dropin_text "$plug_id" "$plug_path")" "$(plugin_login_text "$plug_id" "$plug_path")" "$mark" "${files[@]}") ||
    die "could not write the drop ins of $user as $user${out:+: $out is there and was not written by bootstrap.sh, so it was left as it is}${plug_down:+. And $plug_down}"
}

# Removes, as <user>, a member who left the group of <id>, the drop ins under
# <home> that bootstrap wrote for <id>, and names each other one there that
# is not another instance's. The reload of the user's manager is the user's.
# It runs after <user> left the group and never stops the run: what <user>
# can make fail or hang, it names for removal by hand.
plugin_dropins_clear() { # <user> <home> <id>
  local user=$1 u files=() out mark script line removed=0
  for u in "${plugin_callers[@]}"; do files+=("$(plugin_dropin "$2" "$u")"); done
  files+=("$(plugin_login_file "$2")")
  mark=$(plugin_mark 0)
  mark=${mark%0 }
  script=$(
    cat <<'EOF'
m=$1
g=$2
shift 2
for f; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -f "$f" ] && [ ! -L "$f" ]; then
    case $(head -c 4097 -- "$f" | head -n 1) in
      "$m"*) rm -f -- "$f" 2>/dev/null && echo "- $f" && continue ;;
      "$g"[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]" "*) continue ;;
    esac
  fi
  echo "+ $f"
done
EOF
  )
  if ! out=$(plugin_as "$user" "$script" "$(plugin_mark "$3")" "$mark" "${files[@]}"); then
    echo "bootstrap: could not clear the drop ins of $user as $user; remove by hand, as $user, each tehas-adapter.conf in ${plugin_callers[*]/%/.d} under ~/.config/systemd/user of $user that names $plugin_var/$3/sock, then a daemon-reload of $user's user manager"
    return 0
  fi
  while IFS= read -r line; do
    case $line in
      "- "*) removed=1 ;;
      "+ "*) echo "bootstrap: left ${line#+ } of $user: bootstrap.sh did not write it for the instance $3, or $user cannot remove it; remove it as $user if it names $plugin_var/$3/sock" ;;
    esac
  done <<<"$out"
  [ "$removed" = 0 ] ||
    echo "bootstrap: removed the drop ins tehas-adapter.conf and the adapter socket file adapter-sock.env of the instance $3 from ~/.config/systemd/user and ~/.config/tehas of $user; a daemon-reload of $user's user manager and a restart of its dispatcher, cycles, MCP server and plugin gate are $user's to do; a login shell of $user that is open keeps the old socket directory until its next login"
}

# The one login user the rule of <id> names, or nothing.
plugin_rule_user() { # <id>
  local f=$plugin_sudoers/tehas-$1
  [ -f "$f" ] && [ ! -L "$f" ] || return 0
  grep -v '^#' "$f" | cut -d' ' -f1 | sort -u
}

# The directories of the instance: "<path> <owner> <group> <mode>".
plugin_dirs() { # <id> <login>
  local d=$plugin_var/$1
  printf '%s\n' "$d/view $2 tehas-op-$1 2750" "$d/sock tehas-ad-$1 tehas-$1 2750" \
    "$d/mcp tehas-ad-$1 tehas-$1 2711" \
    "$d/fetch root tehas-$1 770" "$d/staged tehas-ad-$1 tehas-$1 750" "$d/op tehas-op-$1 tehas-op-$1 700" \
    "$d/door root tehas-$1 751"
}

# Writes the record of <id>: one line, the path, world-readable, put in
# place by one rename so no reader sees half of it.
plugin_record() { # <id> <path>
  local new=$plugin_records/.$1.new
  printf '%s\n' "$2" >"$new" || die "could not write $new"
  chmod 644 "$new" || die "could not set the mode of $new"
  mv -f "$new" "$plugin_records/$1" || die "could not write $plugin_records/$1"
}

# Takes the move of an instance directory to keep the id it had (--move).
# Nothing is written here: plugin_plan checks the move with the rest, and
# plugin_apply writes the record once all of it holds.
plugin_move() { # <id> <path>
  [[ $1 =~ ^[0-9a-f]{8}$ ]] || die "not an instance id: $1"
  plain_path "$2" || die "not a plain path: $2"
  plug_move_id=$1 plug_move_path=$2
}

# Checks the move asked for against the records read, and puts it in them.
plugin_plan_move() {
  local id=$plug_move_id path=$plug_move_path i at=""
  [ -n "$id" ] || return 0
  [ -d "$path" ] || die "no directory at $path"
  for i in "${!rec_ids[@]}"; do
    [ "${rec_paths[$i]}" != "$path" ] || die "$path is the instance ${rec_ids[$i]} already; nothing was changed"
    [ "${rec_ids[$i]}" != "$id" ] || at=$i
  done
  [ -n "$at" ] || die "no instance $id is recorded in $plugin_records"
  [ ! -e "${rec_paths[$at]}" ] ||
    die "the directory of the instance $id is still there: ${rec_paths[$at]}; nothing was changed"
  rec_paths[at]=$path
}

# Works out the instance of <user> and checks the whole set. Sets plug_id,
# plug_path, plug_new, plug_home and plug_login_ids. plug_id is empty when
# the user has no instance directory yet. Changes nothing.
plugin_plan() { # <user>
  local user=$1 pw path i name names role f d owner group o uid gid
  plug_id="" plug_path="" plug_new=0 plug_no_ad=0
  pw=$(passwd_of "$user")
  [ -n "$pw" ] || return 0
  IFS=: read -r _ _ uid gid _ plug_home _ <<<"$pw"
  plug_login_ids="$uid $gid"
  plain_path "$plug_home" || die "the home directory of $user is not a plain path; nothing was changed"
  path=$(plugin_instance_of "$user" "$plug_home")
  plain_path "$path" || die "the instance directory of $user is not a plain path; nothing was changed"
  plugin_read_records
  plugin_plan_move
  for i in "${!rec_ids[@]}"; do
    [ "${rec_paths[$i]}" = "$path" ] && plug_id=${rec_ids[$i]}
  done
  [ -z "$plug_move_id" ] || [ "$plug_id" = "$plug_move_id" ] ||
    die "--move names $plug_move_path, but the instance directory of $user is $path; nothing was changed"
  if [ -z "$plug_id" ]; then
    if [ ! -d "$path" ]; then
      plug_path=$path
      return 0
    fi
    for i in "${!rec_ids[@]}"; do
      [ -e "${rec_paths[$i]}" ] ||
        die "the instance ${rec_ids[$i]} was at ${rec_paths[$i]}, which is gone. If $path is that directory moved, run: sudo ./bootstrap.sh root $user --move ${rec_ids[$i]} $path (or clear that instance as host/docs/bootstrap.md gives when it is gone for good); nothing was changed"
    done
    plug_id=$(plugin_id_of "$path")
    [ ! -e "$plugin_records/$plug_id" ] ||
      die "the id $plug_id of $path is the instance at $(cat -- "$plugin_records/$plug_id") already; nothing was changed"
    plug_new=1
    rec_ids+=("$plug_id")
  fi
  plug_path=$path
  # The directory is the login user's, asked as that user, so no user can take
  # another's instance, or a directory of root's, for its own.
  if [ -e "$path" ] && ! timeout -k 5 10 runuser -u "$user" -- test -O "$path" </dev/null >/dev/null 2>&1; then
    die "$path is not $user's, so it is not the instance of $user; nothing was changed"
  fi
  # A recorded instance is taken only by the user it was made for: its rule
  # names that user, or its view is that user's. With the directory there, a
  # view of another user's is refused below; with no view, a directory made
  # again by another user is no proof, so root clears the record first.
  if [ "$plug_new" = 0 ] && [ "$(plugin_rule_user "$plug_id")" != "$user" ]; then
    o=$(owner_of "$plugin_var/$plug_id/view")
    if [ ! -e "$path" ] && { [ -z "$o" ] || [ "${o%% *}" != "${plug_login_ids% *}" ]; }; then
      die "$path is gone, and neither the rule nor the view of the instance $plug_id is $user's, so it is not the instance of $user. If that instance is gone for good, clear it as host/docs/bootstrap.md gives; nothing was changed"
    fi
    [ -n "$o" ] ||
      die "the view of the instance $plug_id is gone and its rule does not name $user, so $path is not taken as the instance of $user. If that instance is gone for good, clear what was made for it, in the order host/docs/bootstrap.md gives: remove the rule $plugin_sudoers/tehas-$plug_id; remove tehas-adapter.conf from ${plugin_callers[*]/%/.d} under ~/.config/systemd/user of the user it was made for, as that user, then a daemon-reload of that user's user manager; stop and remove the units tehas-ad-$plug_id.service, tehas-af-$plug_id.service, tehas-af-$plug_id.timer, tehas-op-$plug_id.socket and tehas-op-$plug_id.service, and the folder <unit>.d of each service; remove $plugin_var/$plug_id; take every member out of the group tehas-$plug_id (gpasswd -M '' tehas-$plug_id); remove the users tehas-ad-$plug_id and tehas-op-$plug_id; end every program that holds the group, by loginctl terminate-user and the cron and at jobs of each user that was in it, or reboot, and remove each set group ID file of the group; keep the group tehas-$plug_id, with no members, since a freed group id is handed to the next group made; then remove the record $plugin_records/$plug_id. With the group kept, $path is refused as a new instance: to use it again, rename the group, groupmod -n tehas-$plug_id-gone tehas-$plug_id, which keeps its id taken, then run this again; or make the instance at another path. Nothing was changed"
  fi

  # No two entries of the whole set share a name, the login user's included.
  names=("$user")
  for i in "${rec_ids[@]}"; do names+=("tehas-$i" "tehas-ad-$i" "tehas-op-$i"); done
  name=$(printf '%s\n' "${names[@]}" | sort | uniq -d | head -n 1)
  [ -z "$name" ] || die "the name $name is taken twice; nothing was changed"

  # An entry that is there already is this instance's, made by an earlier run.
  for role in "${plugin_roles[@]}"; do
    name=tehas-$role-$plug_id
    pw=$(passwd_of "$name")
    if [ -n "$pw" ]; then
      IFS=: read -r _ _ _ gid f _ <<<"$pw"
      if [ "$plug_new" = 1 ] || [ "$f" != "tehas $role $plug_id" ] || [ "$(group_of "$name" | cut -d: -f3)" != "$gid" ]; then
        die "the account $name is there and is not the $role user of the instance $plug_id; nothing was changed"
      fi
    elif [ -n "$(group_of "$name")" ]; then
      die "the group $name is there without its account; nothing was changed"
    fi
  done
  [ -z "$(group_of "tehas-$plug_id")" ] || [ "$plug_new" = 0 ] ||
    die "the group tehas-$plug_id is there and is not the group of $path; nothing was changed"
  # The adapter host of a host with a route table holds the adapter without
  # the instance's repository, and root cannot read the login user's settings,
  # so the adapter host's unit is not written without it. Without --repo, the
  # one its installed unit carries is kept. The plugins part asked by name
  # needs a repository, and so does any run that names an upstream: the
  # adapter host is what those runs came for. The installer's root part may
  # instead meet a host that has an instance and no unit to read, with the
  # --repo it is given naming the place of the releases: it goes on, and
  # plugin_apply leaves the unit and the callers' drop ins out and says the
  # command that adds them.
  [ -n "$plug_repo" ] || plugin_unit_repo "$plug_id"
  if [ -z "$plug_repo" ] && { [ -n "$up_opts" ] || [ "$plug_root" = 0 ]; }; then
    die "the adapter host of the instance $plug_id needs the instance's repository, and $plug_repo_why: run sudo ./bootstrap.sh plugins $user --repo <owner/name>, with the TEHAS_REPO of its settings (sudo ./bootstrap.sh root $user takes --repo too); nothing was changed"
  fi
  [ -n "$plug_repo" ] || plug_no_ad=1
  for f in "${plugin_unit_names[@]}" "${plugin_services[@]/%/.dropin}" sudoers; do
    [[ $f != ad.* ]] || [ "$plug_no_ad" = 0 ] || continue
    case $f in
      sudoers) f=$plugin_sudoers/tehas-$plug_id ;;
      *.dropin) f=$(plugin_unit_dropin_path "${f%.dropin}" "$plug_id") ;;
      *) f=$(plugin_unit_path "$f" "$plug_id") ;;
    esac
    [ ! -e "$f" ] && [ ! -L "$f" ] && continue
    if [ ! -f "$f" ] || [ -L "$f" ] || ! plugin_marked "$f" "$plug_id"; then
      die "$f is there and was not written for the instance $plug_id; nothing was changed"
    fi
  done
  while read -r d owner group _; do
    o=$(owner_of "$d")
    [ -n "$o" ] || continue
    [ -d "$d" ] && [ ! -L "$d" ] || die "$d is there and is not a directory; nothing was changed"
    uid=$(passwd_of "$owner" | cut -d: -f3)
    gid=$(group_of "$group" | cut -d: -f3)
    if [ -z "$uid" ] || [ -z "$gid" ] || [ "${o% *}" != "$uid $gid" ]; then
      die "$d is there and is not $owner:$group; nothing was changed"
    fi
  done < <(plugin_dirs "$plug_id" "$user")

  # Neither plugin user can change the view root's parents, nor the
  # programs' directory and its parents.
  while read -r d; do
    root_only "$d" || die "$d must be root's and written by no one else (a plugin user could change the views under it); nothing was changed"
  done < <(up_to_root "$plugin_var/$plug_id")
  d=$plug_home/tehas/libexec
  if [ -e "$d" ] || [ -L "$d" ]; then
    while read -r f; do
      # shellcheck disable=SC2086  # two numbers
      login_only "$f" $plug_login_ids || die "$f must be root's or $user's and written by no one else (the plugin users run the programs in $d); nothing was changed"
    done < <(up_to_root "$d")
  fi
  # The unit text comes from root's copy: no other account can change it.
  while read -r f; do
    root_only "$f" || die "$f must be root's and written by no one else (the unit text comes from it); nothing was changed"
  done < <(for f in "${plugin_unit_names[@]}"; do echo "$plugin_templates/tehas-$f"; done; up_to_root "$plugin_templates")
  plugin_dropins_check "$user" "$plug_home"
  # Without an upstream option, the upstream the installed unit carries is
  # kept, as the repository is. A run that left the adapter host out reads
  # no upstream: it writes no unit and no drop ins either way.
  [ -n "$up_opts" ] || [ "$plug_no_ad" = 1 ] || plugin_unit_upstream "$plug_id"
  # Without a cap option, the cap the installed door unit carries is kept,
  # as the upstream is: the door and the poll must read the one number.
  [ "$plug_cap_given" = 1 ] || plugin_unit_cap "$plug_id"
  upstream_sources
}

# Runs the system manager on units of the instance plug_id, for six asks
# only: is-enabled --quiet, enable --now, disable --now, reset-failed,
# try-restart, and start, which it waits 10 seconds for. Each is on one or more
# of the instance's own units and nothing else. What systemd said is in
# plug_words.
plugin_units_do() {
  local words=1 unit name wait=()
  case "$1 ${2:-}" in "is-enabled --quiet" | "enable --now" | "disable --now") words=2 ;; "reset-failed "?* | "try-restart "?*) ;; "start "?*) wait=(timeout 10) ;; *) return 2 ;; esac
  # The id has the shape every instance id has, so no glob or empty id makes
  # a unit name that matches units of other instances.
  [[ $plug_id =~ ^[0-9a-f]{8}$ ]] && [ "$#" -gt "$words" ] || return 2
  for unit in "${@:words+1}"; do
    for name in "${plugin_unit_names[@]}"; do
      [ "$unit" != "tehas-${name%%.*}-$plug_id.${name#*.}" ] || continue 2
    done
    return 2
  done
  plug_words=$("${wait[@]}" systemctl "$@" 2>&1)
}

# The proof that a service of <id>, the adapter host (ad) or the operator (op),
# runs fenced and serves. The service being up proves nothing, nor does what the
# system manager shows of the unit: a process without the fences starts, opens
# its sockets and looks right. So the proof reads the running process: NoNewPrivs
# of its status, and for the operator that its network is not the one of
# process 1. Then it waits for the program's own sign that it serves
# (plugin_serves), and for the same start to stand at a look after that: one
# with every fence can still end at a setting it cannot use, or at a call the
# host refuses it. It fails when one does not hold, or when a running process is
# there and does not answer. So does a service that failed, with any status, or
# whose end is not told, as long as no other process of it comes up; of the
# operator that is only said where plugins are off, as nothing waits for it
# then and none runs. One that only does not run is no
# proof either way, and the run says so: the unit is skipped until install.sh
# puts the program in place, and starts at its next start. No release carries
# the operator's program yet, so its absence is said only where plugins count
# as on (plug_on). Two ends of a service are an answer: the
# operator's 77, as it looks at its own fences at each start and takes no job
# without them, and systemd's 226, as the host did not take the unit's mounts.
# That is 2, and the caller says it: no restart mends it. A service that fails
# the proof goes into plug_down, for the last line of the run. plug_seen is 1 where
# a process was seen that holds.
#
# What an earlier start ended with is no answer: a reset-failed by hand leaves
# the status standing and the unit inactive. plug_past has the start each
# service had before this run started it, and an end of that one is not read,
# nor the end of a unit that is inactive. plug_before has the start of each
# service this run had started, one that ran already too, and plug_held the one
# of each that ran as this run restarted it. A service that began anew in this
# run, or that it restarted, has to run, whatever it ended with; and one still
# on the start of plug_held was not restarted, and has the fences of then.
#
# systemd sets both in the new process some moments after it made it, and
# a restart is over before that. So the proof looks again, each time at the
# process that is the main one then, and only fences it read end it well. A
# process that ended between two looks proves nothing; the next one is asked.
# 100 looks with 0.05 s between them are 5 s at the least: systemd took about
# 0.1 s on an idle host, so a busy one has fifty times that, and only a run
# that is going to fail waits for all of it. The adapter host compiles its
# component at each start before it listens, about 5 s on one core of a fast
# server. So where all that is missing is its sign, plug_wait looks more follow,
# with a second between them: 60 s in all.
plug_unproven="" plug_note="" plug_seen=0 plug_end="" plug_cut="" plug_down="" plug_fewer="" plug_refused="" plug_on=unsure plug_words="" plug_wait=55
declare -A plug_past=() plug_before=() plug_held=() plug_said=() plug_stale=()
plugin_nesting="A container gives them once it allows nesting (security.nesting=true in LXD and Incus) and is started again; then run this again."

# What the system manager says of a service, in one answer: asked one by one,
# a restart between two asks makes a state that never was.
plugin_ask() { # <unit>
  local out line
  ask_pid="" ask_ended="" ask_result="" ask_state="" ask_start=""
  out=$(unit_show "$1" -p MainPID -p ExecMainStatus -p Result -p ActiveState -p InvocationID) || return 1
  while IFS= read -r line; do
    case $line in
      MainPID=*) ask_pid=${line#*=} ;;
      ExecMainStatus=*) ask_ended=${line#*=} ;;
      Result=*) ask_result=${line#*=} ;;
      ActiveState=*) ask_state=${line#*=} ;;
      InvocationID=*) ask_start=${line#*=} ;;
    esac
  done <<<"$out"
}

# Whether the service just asked of was stopped, as `stop` on its unit does: at
# rest, with no failure, and ended by the signal of a stop (15), which neither
# program catches. One that ended by itself has another status, and one that
# never ran, or whose failure was reset by hand, has another too.
plugin_stopped() { [ "$ask_state:$ask_result:$ask_ended" = inactive:success:15 ]; }

# Whether this run started the service just asked of anew, or restarted it. The
# system manager gives each start another InvocationID, and none to one that a
# condition of the unit skips, such as a program that is not there.
plugin_begun() { # <unit>
  [ -n "${plug_held[$1]:-}" ] || { [ -n "${plug_before[$1]+x}" ] && [ "${plug_before[$1]}" != "$ask_start" ]; }
}

# When the process of a stat file of /proc began, in the 1/100 s the kernel
# counts in. A program gives itself its name, which stands there raw in brackets
# and may hold a line break or brackets, so the file is read whole and cut at the
# last bracket: numbers alone follow it.
plugin_began() { # <stat file>
  local LC_ALL=C text words
  text=$(cat -- "$1" 2>/dev/null) && [[ $text == *') '* ]] || return 1
  read -ra words <<<"${text##*) }"
  [[ ${words[19]:-} =~ ^[0-9]{1,18}$ ]] && echo "$((10#${words[19]}))"
}

# Whether a main process began before its unit or its drop in was last written:
# what a restart that was refused leaves, in this run or an earlier one. The
# system manager does not tell: after its daemon-reload it shows the new lines
# and asks for no reload, whatever the process began with. Both ages are of now.
# The process's is counted against a process that begins here, so neither a
# clock set anew nor a container's own uptime moves it. A second is given for the
# parts of one that are cut off. 1 is a process that is not older, or is gone, and
# 2 one that is there and whose age cannot be told.
plugin_outlived() { # <ad|op> <id> <pid>
  local began here at now
  if began=$(plugin_began "$plugin_proc/$3/stat") && here=$(plugin_began "$plugin_proc/self/stat") &&
    at=$(find "$(plugin_unit_path "$1.service" "$2")" "$(plugin_unit_dropin_path "$1" "$2")" -printf '%T@\n' 2>/dev/null | sort -n | tail -n 1) &&
    at=${at%.*} && [[ $at =~ ^[0-9]{1,12}$ ]]; then
    printf -v now '%(%s)T' -1
    [ $((here - began)) -gt $(((now - at + 1) * 100)) ] || return 1
    return 0
  fi
  [ -d "$plugin_proc/$3" ] || return 1
  return 2
}

# Sets the time of a service's files to now. One ahead of the clock would make
# each process look older, so it is done before a start or a restart of the
# service, and again where a restart was refused, so that the process that stays
# is older than them. A service that runs on untouched keeps the time of its files.
plugin_files_now() { # <unit>
  local role=${1#tehas-}
  role=${role%%-*}
  touch -c -- "$(plugin_unit_path "$role.service" "$plug_id")" "$(plugin_unit_dropin_path "$role" "$plug_id")" || die "could not set the time of the files of $1"
}

# The program's own sign that it serves, read from the descriptors of its main
# process and the kernel's list of sockets; a socket file proves nothing, as it
# may be left from the process before. The adapter host has read its settings
# and compiled its component before it listens, and the server's socket in mcp/
# is the last the unit has it open. The operator is given its listening socket
# by systemd, so that alone is no sign: it takes a second descriptor of it once
# its look at its own fences has passed. An adapter host of 2.1 has no socket in
# mcp/: `old` asks for one in sock/, which alone says less, as the later ones
# can still fail and end the program.
plugin_serves() { # <ad|op|old> <id> <pid>
  local dir=mcp need=1
  case $1 in op) dir=door need=2 ;; old) dir=sock ;; esac
  { find "$plugin_proc/$3/fd" -type l -printf '%l\n' 2>/dev/null || true; } |
    awk -v dir="$plugin_var/$2/$dir/" -v need="$need" '
      NR == FNR { held[$0]++; next }
      $4 == "00010000" && index($8, dir) == 1 && held["socket:[" $7 "]"] >= need { ok = 1 }
      END { exit !ok }' - "$plugin_proc/net/unix" 2>/dev/null
}

plugin_prove() { # <ad|op> <id>
  local unit line look last why="" mend net init end="" shown="" since="" older
  local ask_pid ask_ended ask_result ask_state ask_start
  unit="tehas-$1-$2.service"
  plug_seen=0 plug_end=""
  mend="check that $(plugin_unit_dropin_path "$1" "$2") is there with the unit's lines and that no drop in after it says otherwise, and restart the unit"
  for ((look = 0, last = 100; look < last; look++)); do
    if [ "$look" -gt 100 ]; then sleep 1; elif [ "$look" -gt 0 ]; then sleep 0.05; fi
    end=""
    plugin_ask "$unit" || { why="could not ask the system manager for the main process of $unit"; break; }
    [[ $ask_pid =~ ^[0-9]+$ ]] || { why="$unit: the system manager gives no MainPID: $(printf %q "$ask_pid")"; break; }
    if [ "$ask_pid" = 0 ]; then
      shown=""
      # A unit that stands failed is not started again by itself.
      [ "$ask_state" != failed ] || last=100
      if [ "$ask_state" = inactive ] || [ "${plug_past[$unit]:-none}" = "$ask_start" ]; then
        case $ask_ended in
          77 | 226) end=down why="$unit did not start in this run: its last end, with status $ask_ended, is of an earlier start; journalctl -u $unit has the lines"; continue ;;
        esac
      else
        case $1:$ask_ended in
          op:77)
            if [[ $(unit_show "$unit" -p PrivateNetwork; unit_show "$unit" -p NoNewPrivileges) =~ (PrivateNetwork|NoNewPrivileges)=no ]]; then
              why="$unit: its program ended at its start, as the fences the unit names do not hold on it; $mend"
              break
            fi ;;&
          op:77 | *:226) return 2 ;;
        esac
      fi
      case $ask_result in
        success) ;;
        ?*)
          end=down why="$unit: it failed with status $ask_ended ($ask_result) before it was seen to serve with its fences; journalctl -u $unit says why"
          [ "$ask_ended" != 0 ] || why="$unit: it failed before its program ran ($ask_result); journalctl -u $unit says why"
          continue ;;
        *) end=down why="the system manager does not say how $unit ended"; continue ;;
      esac
      if [ "$ask_state" != inactive ]; then
        end=down why="$unit has no main process, and the system manager calls it ${ask_state:-nothing}; journalctl -u $unit says why"
        continue
      fi
      if [ -n "${plug_said[$unit]:-}" ]; then
        end=down why="$unit did not start: ${plug_said[$unit]}"
        continue
      fi
      if plugin_begun "$unit"; then
        end=gone why="$unit: this run started it, and it ended with status $ask_ended before it was seen to serve; journalctl -u $unit says why it ended"
        continue
      fi
      if [ -z "$why" ]; then
        if plugin_stopped; then
          echo "bootstrap: $unit is stopped, as by a person, and this run leaves it so: sudo systemctl start $unit starts it"
        elif [ "$1" = ad ] || [ -x "$plug_home/tehas/libexec/tehas-operator" ]; then
          echo "bootstrap: $unit has no main process, so its fences were not seen: run this again once it runs"
        elif [ "$plug_on" != off ]; then
          echo "bootstrap: this release has no plugin operator yet, so $unit does not run and no plugin does: the update that brings it says when to run this step"
        fi
        return 0
      fi
      end=gone why="$unit: its main process ended before it was seen to serve with its fences, and no other runs; journalctl -u $unit says why it ended"
      continue
    fi
    if ! line=$(sed -n 's/^NoNewPrivs:[[:space:]]*//p' -- "$plugin_proc/$ask_pid/status" 2>/dev/null); then
      why="$unit: cannot read the status of its main process $ask_pid from $plugin_proc/$ask_pid/status"
      continue
    fi
    case $line in
      1) ;;
      0) why="$unit: its main process $ask_pid runs with NoNewPrivs 0: the fences the unit names do not hold on it; $mend"; continue ;;
      *) why="$unit: its main process $ask_pid has no NoNewPrivs line in $plugin_proc/$ask_pid/status"; continue ;;
    esac
    if [ "$1" = op ]; then
      net=$(readlink "$plugin_proc/$ask_pid/ns/net") && init=$(readlink "$plugin_proc/1/ns/net") && [ -n "$net" ] && [ -n "$init" ] ||
        { why="$unit: cannot read the network of its main process $ask_pid beside the one of process 1 from $plugin_proc"; continue; }
      [ "$net" != "$init" ] ||
        { why="$unit: its main process $ask_pid is in the network of process 1: the unit's PrivateNetwork does not hold on it; $mend"; continue; }
    fi
    older=0
    plugin_outlived "$1" "$2" "$ask_pid" || older=$?
    if [ "${plug_held[$unit]:-none}" = "$ask_start" ] || [ "$older" = 0 ]; then
      shown="" why="$unit: its main process $ask_pid began before its unit or drop in changed and was not restarted, so it runs with the fences of then; journalctl -u $unit has the lines"
      continue
    fi
    if [ "$older" = 2 ]; then
      shown="" why="$unit: cannot tell from $plugin_proc/$ask_pid/stat whether its main process $ask_pid began before its unit or drop in changed; restart the unit"
      continue
    fi
    # One that serves is asked for once more: only the same start of the same
    # process, still active and still with its sign, has not ended meanwhile.
    # A number alone may be another program's by then.
    if [ "$ask_state" = active ] && [ -n "$ask_start" ] && plugin_serves "$1" "$2" "$ask_pid"; then
      [ "$shown" != "$ask_start $ask_pid" ] || { plug_seen=1; return 0; }
      shown="$ask_start $ask_pid" end=silent why="$unit: its main process $ask_pid served and did not stay; journalctl -u $unit says why"
      last=$((look + 2 > last && look < 100 + plug_wait ? look + 2 : last))
      continue
    fi
    shown="" end=silent why="$unit: its main process $ask_pid runs with ${plug_cut:-its fences}, but did not open its sockets while this run waited; journalctl -u $unit says what it does"
    [ "$1" = ad ] || continue
    # A bind that fails ends the program at once, so one start that has held its
    # sockets for the whole of plug_wait is a program that opens no more. That is
    # counted from the first look after the 100 that saw them, which on a slow
    # host is later: up to a minute more, and no start is counted after that.
    if [ "$look" -ge 100 ] && [ "$ask_state" = active ] && plugin_serves old "$2" "$ask_pid"; then
      if [ "${since#* }" != "$ask_start $ask_pid" ]; then
        since=""
        [ "$look" -ge $((100 + plug_wait)) ] || since="$look $ask_start $ask_pid"
      elif [ $((look - ${since%% *})) -ge $((plug_wait - 1)) ]; then
        plug_seen=1
        return 0
      fi
    else
      since=""
    fi
    last=$((100 + plug_wait))
    [ -z "$since" ] || last=$((${since%% *} + plug_wait))
  done
  case $1:$end:$plug_on in
    op:down:off | op:silent:off)
      echo "bootstrap: $why; plugins are off, so nothing waits for it"
      return 0 ;;
  esac
  echo "bootstrap: $why" >&2
  plug_end=${end:-runs}
  case $1:$end in
    ad:down | ad:gone) end="is down, and a factory does no work without it" ;;
    *:silent) end="is not proven to serve" ;;
    *) end="is not proven to run with the fences its unit names" ;;
  esac
  plug_down+="${plug_down:+; }$unit $end, as the line on it above says"
  return 1
}

# The same question of the fetch-only run, which has a process only while it
# fetches: it is started. One that ends, or that still fetches after the wait,
# took its mounts. One whose end the system manager does not tell is not proven.
plugin_try_fetch() { # <id>
  local unit=tehas-af-$1.service ended
  plug_seen=1
  ! plugin_units_do start "$unit" || return 0
  if ! ended=$(unit_show "$unit" -p ExecMainStatus); then
    echo "bootstrap: could not ask the system manager how $unit ended" >&2
    plug_down+="${plug_down:+; }$unit is not proven to run with the fences its unit names, as the line on it above says"
    return 1
  fi
  [ "$ended" != ExecMainStatus=226 ] || return 2
}

# The adapter host serves the code host's own plugin, and a factory does no work
# without it, so no fence may keep it from starting, nor its fetch-only run.
# Each is asked by itself with its whole drop in, and where the container
# refuses the mounts of that, again with the lines it had in 2.2. Where those
# do not start it either, the whole drop in is put back. A plain host is asked
# once: 226 there is a fault of its own. What was seen goes into plug_fewer or
# plug_down, for the last line of the run.
plugin_fences() { # <ad|af> <id>
  local unit=tehas-$1-$2.service ask=(plugin_prove ad "$2") start=("tehas-ad-$2.service") rc=0 ended="" fewer cause="systemd could not set up its fences"
  [ "$1" = ad ] || { ask=(plugin_try_fetch "$2") start=(); }
  "${ask[@]}" || rc=$?
  [ "$rc" = 2 ] || return "$rc"
  if systemd-detect-virt --container --quiet; then
    plugin_dropin_put "$1" "$2" less
    plugin_units_start "${start[@]}"
    rc=0
    plug_cut="part of its fences"
    "${ask[@]}" || rc=$?
    plug_cut=""
    fewer="$unit runs with part of the fences its unit names, as this container refused the mounts of the others (status 226), and $(plugin_unit_dropin_path "$1" "$2") has the lines it took"
    if [ "$rc" = 1 ]; then
      # One that runs, though it is not proven, runs with the fewer lines.
      [ "$1" != ad ] || [[ $plug_end != @(silent|runs) ]] || plug_fewer+="${plug_fewer:+; }$fewer"
      return 1
    fi
    if [ "$rc:$plug_seen" = 0:1 ]; then
      plug_fewer+="${plug_fewer:+; }$fewer"
      return 0
    fi
    # The status is not asked again: systemd says 0 while it starts the unit anew.
    ended=", and it did not stay up with fewer of them"
    [ "$rc" != 2 ] || ended=" and of the few lines it had in 2.2 too"
    if plugin_no_mounts; then
      plug_refused=1 cause="this host refused the mounts of its fences"
      [ "$rc" != 2 ] || ! plugin_privileged || ended+=", as a privileged container without nesting does"
    fi
    plugin_dropin_put "$1" "$2"
    plugin_units_start
  fi
  case $1 in ad) rc="is down, and a factory does no work without it" ;; *) rc="does not run, so it fetches nothing" ;; esac
  plug_down+="${plug_down:+; }$unit $rc: $cause (status 226)$ended; journalctl -u $unit has the lines"
  return 1
}

# Whether this container refuses every mount, as one without nesting does: the
# first mount systemd makes for a service, tried here in a mount namespace that
# ends with the try, is refused. Anything else that ends a service with 226,
# such as a path a line names that is not there, has its cause in the journal
# alone.
plugin_no_mounts() { ! unshare --mount --propagation slave true 2>/dev/null; }

# Whether root in this container is the host's own root.
plugin_privileged() {
  local inside outside count
  read -r inside outside count 2>/dev/null <"$plugin_proc/self/uid_map" || return 1
  [ "$inside $outside $count" = "0 0 4294967295" ]
}

plugin_dropin_put() { # <role> <id> [less]
  local tmp want
  want=$(plugin_unit_dropin_path "$1" "$2")
  tmp=$(mktemp)
  plugin_unit_dropin_text "$1" "$2" "$plug_path" "${3:-}" >"$tmp"
  install -D -m 644 "$tmp" "$want" || { rm -f "$tmp"; die "could not write $want"; }
  rm -f "$tmp"
}

# Whether the instance's settings turn plugins on, into plug_on: on, off, or
# unsure. The settings load runs instance.env as shell, and takes the switch
# from no other file. Root reads it as its user and runs none of it: a file of
# plain lines alone, <NAME>=<value> with no command in it, says for certain
# what it sets. With any other line, or where it does not read, it is unsure,
# which counts as on: a run never says plugins are off while they may be on. At
# most 65000 bytes are read, and a file that has as many is unsure, as there may
# be more. The dot tells a read that ended well, and keeps the last lines' ends;
# a NUL, which bash would drop, comes as a byte no plain line has.
plugin_read_on() { # <user>
  local LC_ALL=C text last name='[A-Za-z_][A-Za-z0-9_]*' var value
  plug_on=unsure
  text=$(plugin_as "$1" "if [ ! -e \"\$1\" ] && [ ! -L \"\$1\" ]; then echo .; else [ -f \"\$1\" ] && { head -c 65000 -- \"\$1\" && echo .; } | tr '\\0' '\\1'; fi" "$plug_path/instance.env") || return 0
  [[ $text == *. ]] && [ "${#text}" -le 65000 ] || return 0
  text=${text%.}
  var="[$][A-Za-z_]|[$][{]${name}[}]"
  value="([][A-Za-z0-9_./:@%+,=~^-]|$var)*|\"([^\"\\\`$]|$var)*\"|'[^']*'"
  ! grep -qvE "^[[:blank:]]*(#.*|(export[[:blank:]]+)?$name=($value)([[:blank:]]+#.*)?[[:blank:]]*)?$" <<<"$text" || return 0
  last=$(sed -nE 's/^[[:blank:]]*(export[[:blank:]]+)?TEHAS_PLUGIN=//p' <<<"$text" | tail -n 1)
  case ${last%%[[:blank:]]*} in
    on | 1 | '"on"' | '"1"' | "'on'" | "'1'") plug_on=on ;;
    "" | off | 0 | '""' | '"off"' | '"0"' | "''" | "'off'" | "'0'") plug_on=off ;;
  esac
}

# The last line of a run. What keeps the host from what is turned on, or a
# service that is down, ends it with 1.
plugin_last_word() {
  [ -z "$plug_unproven" ] || die "$plug_unproven"
  [ -z "$plug_note" ] || echo "bootstrap: $plug_note"
}

# Has the system manager read the units again, and starts each <unit> enabled. A
# unit that met its start limit is let start again.
plugin_units_start() {
  local unit ask_pid ask_ended ask_result ask_state ask_start
  systemctl daemon-reload || die "the system manager's daemon-reload failed"
  [ "$#" -gt 0 ] || return 0
  # The start a service had before this one, whose end is of the past.
  for unit in "$@"; do
    [[ $unit == *.service ]] || continue
    plug_past[$unit]=""
    plugin_ask "$unit" || continue
    plug_before[$unit]=$ask_start
    [ "$ask_pid" != 0 ] || plug_past[$unit]=$ask_start
  done
  plugin_units_do reset-failed "$@" || true
  plugin_units_do enable --now "$@" || plugin_units_failed enable "$@"
}

# Restarts each <unit> that runs, and keeps the start each service has before
# that. One that is refused leaves the process of then, which looks right.
plugin_units_restart() {
  local unit ask_pid ask_ended ask_result ask_state ask_start
  [ "$#" -gt 0 ] || return 0
  for unit in "$@"; do
    [[ $unit == *.service ]] || continue
    ! plugin_ask "$unit" || [ "$ask_pid" = 0 ] || plug_held[$unit]=$ask_start
  done
  plugin_units_do try-restart "$@" && return 0
  for unit in "$@"; do
    [[ $unit == tehas-@(ad|op)-*.service ]] && [ -n "${plug_held[$unit]:-}" ] || continue
    ! plugin_ask "$unit" || [ "$ask_start" != "${plug_held[$unit]}" ] || plugin_files_now "$unit"
  done
  plugin_units_failed restart "$@"
}

# After a start of <unit>... that failed: says what systemd said, and keeps it
# in plug_said for each unit it names, and in plug_stale that it was a restart,
# after which a unit that is up is still the one of before. The proof and the
# end of plugin_apply look at those: one of them down does not end the run
# before the others are asked. A unit that <enable> left not enabled, or words
# that name none, end it here.
plugin_units_failed() { # <enable|restart> <unit>...
  local verb=$1 unit words named=0
  shift
  words=$(grep -vE '^(Created|Removed) ' <<<"$plug_words" | tr -s '[:space:]' ' ' | cut -c1-600) || true
  words=${words% }
  [ -n "$words" ] || words="no reason was given"
  for unit in "$@"; do
    [ "$verb" = restart ] || plugin_units_do is-enabled --quiet "$unit" || die "could not enable $unit of the instance $plug_id: $words"
  done
  for unit in "$@"; do
    [[ $words == *"$unit"* ]] || continue
    named=1 plug_said[$unit]=$words
    [ "$verb" != restart ] || plug_stale[$unit]=1
  done
  [ "$named" = 1 ] || die "could not $verb $* of the instance $plug_id: $words"
  [ "$verb" = restart ] || verb=start
  echo "bootstrap: a unit of the instance $plug_id did not $verb: $words" >&2
}

# Makes what plugin_plan worked out. Each step is skipped when its result is
# in place, so a second run changes nothing.
plugin_apply() { # <user>
  local user=$1 id=$plug_id role d owner group mode o uid gid home want tmp unit changed=0 restart=() units members=() stood="" unproven=0 rc=0 help
  if [ -z "$id" ]; then
    [ -z "$plug_path" ] || echo "bootstrap: $user has no instance at $plug_path yet; run this again after install.sh for its plugin users"
    return 0
  fi
  if [ -n "$plug_move_id" ]; then
    plugin_record "$id" "$plug_path"
    echo "bootstrap: the instance $id is at $plug_path now"
  fi
  if [ "$plug_new" = 1 ]; then
    install -d -m 755 "$plugin_records" || die "could not make $plugin_records"
    plugin_record "$id" "$plug_path"
    echo "bootstrap: recorded the instance $id at $plug_path"
  fi
  [ -n "$(group_of "tehas-$id")" ] || groupadd --system "tehas-$id" || die "could not make the group tehas-$id"
  for role in "${plugin_roles[@]}"; do
    [ -n "$(passwd_of "tehas-$role-$id")" ] ||
      useradd --system --user-group --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin \
        --comment "tehas $role $id" "tehas-$role-$id" || die "could not make the user tehas-$role-$id"
  done
  # The group is the login user's alone: every other member leaves it, such as
  # a user the instance was made for before it moved to this one. The members
  # are split on commas only, so none is a pattern, and an empty one is skipped.
  mapfile -t members < <(plugin_others "$id" "$user")
  # Every member leaves before anything runs as one of them.
  for o in "${members[@]}"; do
    gpasswd -d "$o" "tehas-$id" >/dev/null || die "could not take $o out of the group tehas-$id"
  done
  for o in "${members[@]}"; do
    IFS=: read -r _ _ uid _ _ home _ <<<"$(passwd_of "$o")"
    if [ -n "$uid" ]; then
      echo "bootstrap: $o is no longer in the group tehas-$id; its programs that run now keep the group tehas-$id until they end, and with it $plugin_var/$id/fetch and $plugin_var/$id/staged; loginctl terminate-user $o ends its user manager, user@$uid.service, and its sessions, not its cron or at jobs, which a reboot ends; a set group ID file of tehas-$id that it made keeps the group past both, so root finds and removes those (find / -path /proc -prune -o -type f -group tehas-$id -perm -2000 -user $o -print); bootstrap ends none of them"
    else
      echo "bootstrap: $o is no longer in the group tehas-$id"
    fi
    [ -z "$uid" ] || plugin_dropins_clear "$o" "$home" "$id"
  done
  case ",$(group_of "tehas-$id" | cut -d: -f4)," in
    *",$user,"*) ;;
    *)
      usermod -aG "tehas-$id" "$user" || die "could not add $user to the group tehas-$id"
      echo "bootstrap: $user is in the group tehas-$id; its services have it once its user manager, user@${plug_login_ids% *}.service, starts again (a reboot does it)"
      ;;
  esac
  install -d -m 755 "$plugin_var" "$plugin_var/$id" || die "could not make $plugin_var/$id"
  while read -r d owner group mode; do
    # 700 at birth, so no moment has a fresh directory readable by others.
    [ -d "$d" ] || mkdir -m 700 "$d" || die "could not make $d"
    uid=$(passwd_of "$owner" | cut -d: -f3)
    gid=$(group_of "$group" | cut -d: -f3)
    o=$(owner_of "$d")
    [ "${o% *}" = "$uid $gid" ] || chown "$owner:$group" "$d" || die "could not give $d to $owner:$group"
    # Five digits, so a stray setuid or setgid bit goes too: a shorter
    # numeric mode keeps the setuid bit, as the real chmod shows.
    [ "${o##* }" = "$mode" ] || chmod "00$mode" "$d" || die "could not set the mode of $d"
  done < <(plugin_dirs "$id" "$user")
  tmp=$(mktemp)
  for unit in "${plugin_unit_names[@]}"; do
    [ "$unit" != ad.service ] || [ "$plug_no_ad" = 0 ] || continue
    want=$(plugin_unit_path "$unit" "$id")
    [ ! -e "$want" ] || stood+=" ${want##*/} "
    # A run that left the adapter host out renders only the fetch and operator
    # units, which carry no repository: the placeholder keeps the check of
    # plugin_unit_text whole for the unit that would.
    plugin_unit_text "$plugin_templates/tehas-$unit" "$id" "$plug_path" "$user" "$plug_home" "${plug_login_ids% *}" "${plug_repo:-none/none}" >"$tmp" ||
      { rm -f "$tmp"; die "could not read $plugin_templates/tehas-$unit"; }
    cmp -s "$tmp" "$want" && continue
    # A unit that was there with other text is restarted, if it runs, once
    # the new text is loaded.
    [ ! -e "$want" ] || restart+=("${want##*/}")
    install -D -m 644 "$tmp" "$want" || { rm -f "$tmp"; die "could not write $want"; }
    changed=1
  done
  # Each service's drop in, beside its unit. A service whose unit stood before
  # this run is restarted, if it runs, once its drop in is loaded, a first one
  # too; its name goes in once, from either change. A run that leaves the
  # adapter host out writes no unit, so it writes no drop in for one either.
  for role in "${plugin_services[@]}"; do
    [ "$role" != ad ] || [ "$plug_no_ad" = 0 ] || continue
    want=$(plugin_unit_dropin_path "$role" "$id")
    plugin_unit_dropin_text "$role" "$id" "$plug_path" >"$tmp"
    cmp -s "$tmp" "$want" && continue
    unit=tehas-$role-$id.service
    case " ${restart[*]-} " in *" $unit "*) ;; *) [[ $stood != *" $unit "* ]] || restart+=("$unit") ;; esac
    install -D -m 644 "$tmp" "$want" || { rm -f "$tmp"; die "could not write $want"; }
    changed=1
  done
  plugin_rule_text "$id" "$user" "$plug_path" >"$tmp"
  want=$plugin_sudoers/tehas-$id
  if ! cmp -s "$tmp" "$want"; then
    visudo -cf "$tmp" >/dev/null 2>&1 || { rm -f "$tmp"; die "visudo does not accept the rule for the instance $id"; }
    install -D -m 440 "$tmp" "$want" || { rm -f "$tmp"; die "could not write $want"; }
  fi
  rm -f "$tmp"
  # Loaded and enabled when a text changed or a unit is not enabled, so a run
  # after a failed enable, or after a unit was disabled by hand, mends it.
  units=("tehas-op-$id.socket" "tehas-op-$id.service")
  [ "$plug_no_ad" = 1 ] || units=("tehas-ad-$id.service" "${units[@]}")
  # The fetch-only timer of 10.8 fetches the signed list from the upstream:
  # with none named there is nothing for it to fetch, so it stands out and
  # the run that names an upstream is what brings it (no step by a person).
  if [ -n "$plug_up" ]; then
    units+=("tehas-af-$id.timer")
  fi
  # A unit the system manager has not read since its file changed, as after a
  # daemon-reload that failed, is read again and restarted, as a changed one is.
  # So is a service whose process is older than its files, which a restart that
  # was refused leaves.
  for unit in "${units[@]}" "tehas-af-$id.service"; do
    if [ "$(unit_show "$unit" -p NeedDaemonReload)" != NeedDaemonReload=yes ]; then
      [[ $unit == tehas-@(ad|op)-*.service ]] || continue
      role=${unit#tehas-} role=${role%%-*} o=$(unit_show "$unit" -p MainPID)
      [[ $o =~ ^MainPID=[1-9][0-9]*$ ]] || continue
      plugin_outlived "$role" "$id" "${o#*=}" || continue
    fi
    changed=1
    case " ${restart[*]} " in *" $unit "*) ;; *) restart+=("$unit") ;; esac
  done
  for unit in "${units[@]}"; do
    [ "$changed" = 0 ] || break
    plugin_units_do is-enabled --quiet "$unit" || changed=1
  done
  # One that stands failed is started again, so the proof below asks this
  # host as it is now and not what an earlier start met. So is a service that
  # does not run though its program is there, as after a reset-failed by hand,
  # but not one a person stopped: that one is left as it is, with its socket,
  # unless the socket failed, which nobody's stop does.
  if [ "$changed" = 0 ]; then
    local stopped=" " start=() ask_pid ask_ended ask_result ask_state ask_start
    for unit in "${units[@]}"; do
      case $(unit_show "$unit" -p ActiveState):$unit in
        ActiveState=failed:*) changed=1 ;;
        ActiveState=inactive:*.service)
          o=tehas-operator
          [[ $unit != tehas-ad-* ]] || o=tehas-adapter
          if plugin_ask "$unit" && plugin_stopped; then
            stopped+="$unit "
            [[ $unit != tehas-op-* ]] || [ "$(unit_show "${unit%.service}.socket" -p ActiveState)" = ActiveState=failed ] || stopped+="${unit%.service}.socket "
          elif [ -x "$plug_home/tehas/libexec/$o" ]; then
            changed=1
          fi ;;
      esac
    done
    for unit in "${units[@]}"; do [[ $stopped == *" $unit "* ]] || start+=("$unit"); done
    units=(${start[@]+"${start[@]}"})
  fi
  if [ "$changed" = 1 ]; then
    for unit in ${units[@]+"${units[@]}"}; do
      [[ $unit == *.service ]] || continue
      [[ " ${restart[*]-} " == *" $unit "* ]] || [ "$(unit_show "$unit" -p MainPID)" = MainPID=0 ] || continue
      plugin_files_now "$unit"
    done
    plugin_units_start ${units[@]+"${units[@]}"}
  fi
  plugin_units_restart ${restart[@]+"${restart[@]}"}
  # All are asked before the run fails, so one that fails hides nothing of the
  # others. The caller says the last word: `root` has the user part to do before
  # that. The adapter host is asked before anything of the user's is written,
  # which can stop the run: it has tried its whole drop in, and where the
  # container refuses that it is down until it is asked here. The fetch-only
  # run is asked where a container may refuse it and an upstream is there to
  # fetch from.
  if [ "$plug_no_ad" = 0 ]; then
    plugin_fences ad "$id" || unproven=1
    if [ -n "$plug_up" ] && systemd-detect-virt --container --quiet; then plugin_fences af "$id" || unproven=1; fi
  fi
  # The adapter host stands wherever its unit stands, and its callers reach
  # it through the socket directory: the drop ins and the person's file come
  # with the unit, upstream or none, since 2.2 left the factory no other
  # road to GitHub. A run that leaves the unit out takes out what an earlier
  # run wrote, as it does for a member who left the group.
  if [ "$plug_no_ad" = 1 ]; then
    plugin_dropins_clear "$user" "$plug_home" "$id"
  else
    plugin_dropins_write "$user"
  fi
  # The fetch-only timer follows the upstream alone, whether the adapter
  # host's unit stands or not: a run that names none takes out a timer an
  # earlier run left standing, so none wakes every 15 minutes on a host with
  # nothing to fetch.
  if [ -z "$plug_up" ] && plugin_units_do is-enabled --quiet "tehas-af-$id.timer"; then
    plugin_units_do disable --now "tehas-af-$id.timer" ||
      die "could not take the fetch-only timer of the instance $id out"
  fi
  plugin_read_on "$user"
  plugin_prove op "$id" || rc=$?
  [ "$rc" != 1 ] || unproven=1
  # A unit that did not start and has no proof of its own: the operator's
  # socket, the fetch-only run and its timer.
  for unit in "${!plug_said[@]}"; do
    case $unit in tehas-ad-* | tehas-op-*.service) continue ;; esac
    if [ "$(unit_show "$unit" -p ActiveState)" = ActiveState=active ]; then
      [ -n "${plug_stale[$unit]:-}" ] || continue
      unproven=1
      plug_down+="${plug_down:+; }$unit is up as it was before its unit changed: it did not restart, as systemd says above"
      continue
    fi
    if [[ $unit == tehas-op-* ]] && [ "$plug_on" = off ]; then
      echo "bootstrap: $unit did not start; plugins are off, so nothing waits for it"
      continue
    fi
    unproven=1
    plug_down+="${plug_down:+; }$unit did not start, as systemd says above"
  done
  if [ "$rc" = 2 ] || [ -n "$plug_fewer" ]; then
    unit=tehas-op-$id.service
    help=$plugin_nesting
    systemd-detect-virt --container --quiet || help="This is no container: journalctl -u $unit says what stands in the way; put that right, then run this again."
    if [ "$plug_on" != off ]; then
      unproven=1
      [ "$rc" != 2 ] || plug_note="no plugin runs on this host, as it does not give $unit the fences its unit names (journalctl -u $unit has the line)${plug_fewer:+; }"
      plug_note+="$plug_fewer. $help"
      case $rc:$plug_on in
        2:on) plug_note+=" The other way is to run without plugins, with TEHAS_PLUGIN off" ;;
        *:unsure) plug_note+=" Plugins count as on here, as root cannot tell for certain from $plug_path/instance.env" ;;
      esac
    else
      [ "$rc" != 2 ] || plug_note="this host does not give $unit the fences its unit names, so it does not run; plugins are off, so nothing waits for it${plug_fewer:+; }"
      plug_note+="$plug_fewer. $help"
    fi
  fi
  # The note says the way out already where there is one.
  [ -z "$plug_refused" ] || [ -n "$plug_note" ] || plug_down+=". $plugin_nesting"
  if [ "$unproven" = 1 ]; then
    plug_unproven=$plug_down${plug_down:+${plug_note:+; }}$plug_note
  fi
  if [ "$plug_no_ad" = 1 ]; then
    echo "bootstrap: plugin part done for the instance $id ($plug_path): tehas-op-$id and tehas-af-$id, their units, and the rule $want; no repository was named and none stands on an installed unit, so the adapter host unit and the callers' drop ins were left out and no call of this instance reaches the code host. To add them: run sudo ./bootstrap.sh plugins $user --repo <owner/name>, the TEHAS_REPO of the instance's settings"
  else
    [ -n "$plug_unproven" ] || echo "bootstrap: plugin part done for the instance $id ($plug_path): tehas-ad-$id and tehas-op-$id, their units, and the rule $want"
    echo "bootstrap: $user's dispatcher, cycles, MCP server and plugin gate reach the adapter host only once $user's user manager has the group tehas-$id, after a reboot or with no program of $user's left running and a new login, and after a daemon-reload of $user's user manager and a restart of those units"
    echo "bootstrap: after that login, $user starts the dispatcher with systemctl --user enable --now tehas-dispatch.timer tehas-dispatch.path"
  fi
}

do_plugins() { # <user> [--repo <owner/name>] [--move <id> <path>] [<upstream options>]
  local user=${1:-} move=() repo=()
  local usage="usage: sudo ./bootstrap.sh plugins <user> [--repo <owner/name>] [--component-max <bytes>] [--move <id> <path>] $up_usage"
  [ -n "$user" ] || { echo "$usage" >&2; exit 64; }
  shift
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --repo) [ "$#" -ge 2 ] && [ "${#repo[@]}" = 0 ] || { echo "$usage" >&2; exit 64; }; repo=("$2"); shift 2 ;;
      --component-max) [ "$#" -ge 2 ] && [ "$plug_cap_given" = 0 ] || { echo "$usage" >&2; exit 64; }; plugin_cap "$2"; shift 2 ;;
      --move) [ "$#" -ge 3 ] && [ "${#move[@]}" = 0 ] || { echo "$usage" >&2; exit 64; }; move=("$2" "$3"); shift 3 ;;
      --upstream | --upstream-spki | --upstream-cert | --upstream-cert-key)
        if [ "$#" -lt 2 ] || ! upstream_opt "$1" "$2"; then echo "$usage" >&2; exit 64; fi
        shift 2 ;;
      *) echo "$usage" >&2; exit 64 ;;
    esac
  done
  upstream_given
  [ "$(id -u)" = 0 ] || die "the plugins part must run as root: sudo ./bootstrap.sh plugins $user"
  [[ $user =~ ^[a-z_][a-z0-9_-]*$ ]] || die "not a plain account name: $user"
  [ -n "$(passwd_of "$user")" ] || die "no such user: $user"
  [ "${#repo[@]}" = 0 ] || plugin_repo "${repo[0]}"
  [ "${#move[@]}" = 0 ] || plugin_move "${move[@]}"
  upstream_sources
  plugin_plan "$user"
  plugin_apply "$user"
  plugin_last_word
}

# The adapter host's unit on standard output, as plugin_apply writes it for the
# account that asks. Any account may: it reads the template and the passwd.
do_adapter_unit() { # <id> <instance directory> <owner/name> [<upstream options>]
  local id=${1:-} path=${2:-} project=${3:-} user uid home
  local usage="usage: ./bootstrap.sh adapter-unit <id> <instance directory> <owner/name> $up_usage"
  [ "$#" -ge 3 ] || { echo "$usage" >&2; exit 64; }
  shift 3
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --upstream | --upstream-spki | --upstream-cert | --upstream-cert-key) ;;
      *) echo "$usage" >&2; exit 64 ;;
    esac
    if [ "$#" -lt 2 ] || ! upstream_opt "$1" "$2"; then echo "$usage" >&2; exit 64; fi
    shift 2
  done
  upstream_given
  [[ $id =~ ^[0-9a-f]{8}$ ]] || die "not an instance id: $id"
  user=$(id -un)
  IFS=: read -r _ _ uid _ _ home _ <<<"$(passwd_of "$user")"
  if ! plain_path "$path" || ! plain_path "$home"; then die "not two plain paths: $path and $home"; fi
  plugin_unit_text "$plugin_templates/tehas-ad.service" "$id" "$path" "$user" "$home" "$uid" "$project"
}

# --- shared -------------------------------------------------------------------
home_paths() {
  [ -f "$root/lib/paths.sh" ] || die "lib/paths.sh is missing from this checkout"
  # shellcheck source=lib/paths.sh
  . "$root/lib/paths.sh"
  tehas_tool_paths
}

# First x.y.z in a command's output, or nothing.
version_of() { "$@" 2>/dev/null | grep -o -E '[0-9]+\.[0-9]+\.[0-9]+' | head -n 1 || true; }

found_node() { version_of node --version; }
found_jq() { version_of jq --version; }
found_tsc() { version_of tsc --version; }
found_bun() { version_of bun --version; }
found_pi() { version_of pi --version; }
found_ctx7() { version_of ctx7 --version; }
found_parallel() { version_of parallel-cli --version; }
# The MCP server is built static, so a toolchain without the musl target is
# not the one install.sh needs.
found_rust() {
  grep -qx x86_64-unknown-linux-musl < <(rustup target list --installed 2>/dev/null) || return 0
  version_of rustc --version
}
found_vipune() { version_of vipune version; }
found_oo() { version_of oo --version; }
found_cbm() { version_of codebase-memory-mcp --version; }
# git in <checkout>, with no hook and no file system monitor. The words are those
# of console/core/src/git_pins.rs, and console/xtask/tests/git_starts.rs holds
# them and the one text of this function.
pinned_git() { # <checkout> <word>...
  local dir=$1 name pins=(-c core.hooksPath=/dev/null -c core.fsmonitor=false
    -c fetch.recurseSubmodules=false -c submodule.recurse=false)
  shift
  for name in applypatch-msg pre-applypatch post-applypatch pre-commit \
    pre-merge-commit prepare-commit-msg commit-msg post-commit pre-rebase \
    post-checkout post-merge pre-push pre-receive update proc-receive \
    post-receive post-update reference-transaction push-to-checkout pre-auto-gc \
    post-rewrite sendemail-validate fsmonitor-watchman p4-changelist \
    p4-prepare-changelist p4-post-changelist p4-pre-submit post-index-change; do
    pins+=(-c "hook.$name.enabled=false")
  done
  while IFS= read -r -d '' name; do
    name=${name#hook.}
    case $name in *.*) name=${name%.*} ;; *) name= ;; esac
    pins+=("--config-env=hook.$name.enabled=TEHAS_HOOK_OFF")
  done < <(unset GIT_CONFIG && git -C "$dir" config --name-only -z --get-regexp '^hook\.')
  # 1 says that the settings hold none.
  wait "$!" || [ "$?" = 1 ] || return 128
  TEHAS_HOOK_OFF=false git -C "$dir" "${pins[@]}" "$@"
}
# What git says of the host's pi-rukas clone.
rukas_git() { pinned_git "$TEHAS_HOME/repos/pi-rukas" "$@"; }
# pi-rukas counts as there when the link Pi finds it by leads to the bundles of
# the clone, which are newer than its files but the hidden ones and those a build
# makes, and those are the commit's. A run takes that link away before it moves
# the clone and sets it last, so one that stopped halfway is made again.
found_rukas() {
  local dir=$TEHAS_HOME/repos/pi-rukas built
  built=$dir/extension/aot/.built
  [ "$HOME/.pi/agent/extensions/pi-rukas" -ef "$dir/extension/aot" ] && [ -f "$built" ] || return 0
  [ -z "$(find "$dir" \( -name '.*' -o -name node_modules -o -path "$dir/dist" -o -path "$dir/extension/aot" \) -prune \
    -o -type f -newer "$built" -print -quit 2>/dev/null)" ] || return 0
  rukas_git diff --quiet HEAD >/dev/null 2>&1 || return 0
  rukas_git rev-parse HEAD 2>/dev/null || true
}
# The instance's PI_RUKAS_FOLLOW and PI_RUKAS_REPO win over versions.env's, as
# in sandbox/build.sh, so the clone follows the pi-rukas the image does. The
# settings are loaded as every command loads them, which takes a console: with
# none yet, pi-rukas waits for install.sh anyway. Returns 78 when they do not load.
instance_rukas() {
  local loaded
  [ -x "$root/libexec/console" ] || [ -x "$TEHAS_HOME/libexec/console" ] || return 0
  # shellcheck source=lib/config.sh
  . "$root/lib/config.sh"
  [ -f "$(tehas_instance_dir)/instance.env" ] || return 0
  loaded=$(tehas_load >/dev/null && printf '%s\n%s\n' "${PI_RUKAS_FOLLOW:-}" "${PI_RUKAS_REPO:-}") || return 78
  { read -r PI_RUKAS_FOLLOW; read -r PI_RUKAS_REPO; } <<<"$loaded"
}
# The console of the release, or the installed one.
console_of() {
  local console=$root/libexec/console
  [ -x "$console" ] || console=$TEHAS_HOME/libexec/console
  printf '%s\n' "$console"
}
# What is expected is the commit PI_RUKAS_FOLLOW names now, a release's pin or
# the newest tag of a checkout's line, as the console names it. Otherwise why
# not, and 2 when there is no console yet.
rukas_head() {
  local console target
  console=$(console_of)
  [ -x "$console" ] || { echo "after install.sh: no console names the commit"; return 2; }
  target=$("$console" rukas target "${PI_RUKAS_FOLLOW:-}" "${PI_RUKAS_REPO:-}") ||
    { echo "no pi-rukas commit answers to PI_RUKAS_FOLLOW in the repository of PI_RUKAS_REPO"; return 1; }
  printf '%s\n' "${target%% *}"
}

# --- check --------------------------------------------------------------------
# An npm tool is present as user sees it: its version on the tree versions.env
# records. Another tree at the same version is one user replaces.
found_npm() { # <tree name> <found function> <lockfile sha256>
  local found
  found=$("$2")
  [ -z "$found" ] || pin_installed "$1" "$3" || found="$found, not the pinned tree"
  printf '%s\n' "$found"
}
found_pi_tree() { found_npm pi found_pi "$PI_LOCK_SHA256"; }
found_ctx7_tree() { found_npm ctx7 found_ctx7 "$CTX7_LOCK_SHA256"; }
found_parallel_tree() { found_npm parallel-web-cli found_parallel "$PARALLEL_CLI_LOCK_SHA256"; }

# The newest git that tehas was tried with, as console/core/src/git_pins.rs has
# it. `check` says one that is newer; it changes no exit status.
git_tried=2.56
git_note() { # <version found>
  local found=${1%.*}
  if [ -z "$found" ]; then
    echo "note: the version of git could not be read"
  elif [ "$found" != "$git_tried" ] && [ "$(printf '%s\n' "$found" "$git_tried" | sort -V | tail -n 1)" = "$found" ]; then
    echo "note: git $1 is newer than $git_tried, the newest that tehas was tried with"
  fi
}

do_check() {
  local rc=0 name want found tool part
  home_paths
  instance_rukas || exit 78
  line() { # name found expected
    local mark=ok
    [ "$2" = "$3" ] || { mark=DIFFERS; [ -n "$2" ] || mark=MISSING; rc=1; }
    printf '%-22s %-42s %-42s %s\n' "$1" "${2:--}" "$3" "$mark"
  }
  printf '%-22s %-42s %-42s %s\n' TOOL FOUND EXPECTED ""
  while read -r name found want; do
    line "$name" "$("$found")" "$want"
  done <<EOF
node found_node $NODE_VERSION
jq found_jq $JQ_VERSION
tsc found_tsc $TSC_VERSION
bun found_bun $BUN_VERSION
pi found_pi_tree $PI_VERSION
ctx7 found_ctx7_tree $CTX7_VERSION
parallel-cli found_parallel_tree $PARALLEL_CLI_VERSION
rust found_rust $RUST_VERSION
vipune found_vipune $VIPUNE_VERSION
oo found_oo $OO_VERSION
codebase-memory-mcp found_cbm $CBM_VERSION
pi-rukas found_rukas $(rukas_head || true)
EOF
  # System tools: present is enough, the version is shown for the record.
  for tool in docker git curl openssl flock minisign shellcheck unzip; do
    if command -v "$tool" >/dev/null 2>&1; then
      printf '%-22s %-42s %-42s %s\n' "$tool" "$(version_of "$tool" --version)" "(any)" ok
    else
      printf '%-22s %-42s %-42s %s\n' "$tool" "-" "(any)" MISSING
      rc=1
    fi
  done
  ! command -v git >/dev/null 2>&1 || git_note "$(version_of git --version)"
  check() { # name command...
    local name=$1
    shift
    if "$@" >/dev/null 2>&1; then
      printf '%-22s %-42s %-42s %s\n' "$name" yes yes ok
    else
      printf '%-22s %-42s %-42s %s\n' "$name" no yes MISSING
      rc=1
    fi
  }
  check "docker compose" docker compose version
  check "docker buildx" docker buildx version
  check "docker without sudo" docker info
  lingering() { [ "$(loginctl show-user "$(id -un)" -p Linger --value)" = yes ]; }
  check "lingering" lingering
  # Root's to install, so they are reported and do not fail the check. The three
  # verdicts come from one helper over the table slice_install writes from, so a
  # line's name is the installed file's own name and one verdict is one code path.
  check_part() { # <shipped> <installed>
    local shipped=$1 installed=$2
    if [ ! -f "$installed" ]; then
      echo "$(basename "$installed"): missing (sudo ./bootstrap.sh slice)"
    elif cmp -s "$shipped" "$installed"; then
      echo "$(basename "$installed"): in place"
    else
      echo "$(basename "$installed"): differs (sudo ./bootstrap.sh slice)"
    fi
  }
  for part in "${slice_parts[@]}"; do
    check_part "${part%% *}" "${part##* }"
  done
  return "$rc"
}

# --- user ---------------------------------------------------------------------
# fetch <url> <sha256> <file>: download and verify; a kept download is reused.
# A download that breaks is tried again; one that does not match its sum is not.
fetch() {
  local url=$1 sha=$2 to=$3
  if [ ! -f "$to" ] || ! echo "$sha  $to" | sha256sum -c --status; then
    again "$url" download "$url" "$to" || die "could not download $url"
  fi
  echo "$sha  $to" | sha256sum -c --status || die "checksum mismatch for $(basename "$to")"
}
# <url> <file>: a download cut short leaves nothing at <file>.
download() {
  curl -fsSL "$1" -o "$2.part" && mv -f "$2.part" "$2" && return 0
  rm -f "$2.part"
  return 1
}

# step <name> <found function> <expected> <install function>
step() {
  local name=$1 found
  found=$("$2")
  if [ "$found" = "$3" ]; then
    echo "bootstrap: $name $3 is present"
    return 0
  fi
  echo "bootstrap: installing $name $3${found:+ (replacing $found)}"
  "$4"
  found=$("$2")
  [ "$found" = "$3" ] || die "$name is ${found:-missing} after installing, expected $3"
}

install_node() {
  fetch "https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION-linux-x64.tar.xz" "$NODE_SHA256" "$dl/node.tar.xz"
  rm -rf "$TEHAS_HOME/tools/node"
  mkdir -p "$TEHAS_HOME/tools/node"
  tar -xJf "$dl/node.tar.xz" -C "$TEHAS_HOME/tools/node" --strip-components=1
}
# The system's jq stays for bootstrap.sh itself. No installed tehas command runs
# jq: this pinned one is for the gate and the shell tests on a host that works on
# a checkout, and for a person's jq in the manual, found first because
# lib/paths.sh puts $TEHAS_HOME/bin ahead of the system's.
install_jq() {
  fetch "https://github.com/jqlang/jq/releases/download/jq-$JQ_VERSION/jq-linux-amd64" "$JQ_SHA256" "$dl/jq"
  install -m 755 "$dl/jq" "$TEHAS_HOME/bin/jq"
}
# The kit's type check runs the tsc it finds on PATH at the pinned version. The
# tarball holds tsc and the lib files it reads beside it, so the package is
# kept whole under tools/tsc and tsc is linked into bin.
install_tsc() {
  fetch "https://registry.npmjs.org/@typescript/typescript-linux-x64/-/typescript-linux-x64-$TSC_VERSION.tgz" "$TSC_SHA256" "$dl/tsc.tgz"
  rm -rf "$TEHAS_HOME/tools/tsc"
  mkdir -p "$TEHAS_HOME/tools/tsc"
  tar -xzf "$dl/tsc.tgz" -C "$TEHAS_HOME/tools/tsc" --strip-components=1
  ln -sfn "$TEHAS_HOME/tools/tsc/lib/tsc" "$TEHAS_HOME/bin/tsc"
}
install_bun() {
  fetch "https://github.com/oven-sh/bun/releases/download/bun-v$BUN_VERSION/bun-linux-x64.zip" "$BUN_SHA256" "$dl/bun.zip"
  unzip -qo "$dl/bun.zip" -d "$dl"
  mkdir -p "$HOME/.bun/bin"
  install -m 755 "$dl/bun-linux-x64/bun" "$HOME/.bun/bin/bun"
}
# --- npm pins ---------------------------------------------------------------
# An npm tool is installed from a tree pinned beside versions.env:
# host/npm/<name>/package.json names one version, and package-lock.json fixes
# every package in that tree by hash. npm ci installs exactly that tree and
# refuses a package whose hash does not match the lockfile, so the tool and all
# of its dependencies are fixed. The copy lives under tools/npm and the tool's
# own commands are linked into the npm prefix's bin directory, which is on PATH.
#
# <name>|<package>|<version>|<lockfile sha256>
# Both halves of a pin have to be in versions.env. Without this loop a missing
# hash aborts on set -u with an unbound variable instead of a bootstrap: line.
for pin_key in PI_VERSION PI_LOCK_SHA256 CTX7_VERSION CTX7_LOCK_SHA256 \
  PARALLEL_CLI_VERSION PARALLEL_CLI_LOCK_SHA256; do
  [ -n "${!pin_key-}" ] ||
    die "host/versions.env has no $pin_key: an npm pin is its version and its lockfile hash together"
done

npm_pins=(
  "pi|@earendil-works/pi-coding-agent|$PI_VERSION|$PI_LOCK_SHA256"
  "ctx7|ctx7|$CTX7_VERSION|$CTX7_LOCK_SHA256"
  "parallel-web-cli|parallel-web-cli|$PARALLEL_CLI_VERSION|$PARALLEL_CLI_LOCK_SHA256"
)

pin_src() { echo "$root/host/npm/$1"; }
pin_tree() { echo "$TEHAS_HOME/tools/npm/$1"; }

# The version a pinned tree names for its package, one line each: what its
# package.json asks for, what the lockfile recorded, and what it resolved. All
# three must be the version in versions.env.
pin_versions() { # <name> <package>
  local src=$1 pkg=$2
  jq -r --arg p "$pkg" '.dependencies[$p] // "-"' "$src/package.json" 2>/dev/null
  jq -r --arg p "$pkg" '.packages as $pk
    | ($pk[""].dependencies[$p] // "-"), ($pk["node_modules/" + $p].version // "-")' \
    "$src/package-lock.json" 2>/dev/null
}

# Stop before anything is installed when a pinned tree is not the one recorded
# in versions.env: a lockfile that is not the file whose hash is there, or a
# version that is not the one here. Both mean a pin nobody changed on purpose.
check_pins() {
  local entry name pkg ver sha src found
  for entry in "${npm_pins[@]}"; do
    IFS='|' read -r name pkg ver sha <<<"$entry"
    src=$(pin_src "$name")
    [ -r "$src/package.json" ] && [ -r "$src/package-lock.json" ] ||
      die "$src is missing from this checkout: cannot install $pkg $ver"
    echo "$sha  $src/package-lock.json" | sha256sum --status -c - ||
      die "checksum mismatch for the npm pin $name: $src/package-lock.json is not the file recorded in host/versions.env"
    found=$(pin_versions "$src" "$pkg")
    [ "$found" = "$(printf '%s\n%s\n%s' "$ver" "$ver" "$ver")" ] ||
      die "the npm pin $name says $(printf '%s' "$found" | tr '\n' '/') for $pkg; host/versions.env says $ver. Change a tree and its version together"
  done
}

# Is the tree installed under tools/npm the one versions.env records? npm ci
# installs from a copy of the pinned lockfile, so its hash is the whole test.
pin_installed() { # <name> <lockfile sha256>
  local dir
  dir=$(pin_tree "$1")
  [ -r "$dir/package-lock.json" ] || return 1
  echo "$2  $dir/package-lock.json" | sha256sum --status -c -
}

# Install one pinned tree and put the commands of its package on PATH. The new
# tree is built in a staging directory beside the installed one and moved into
# place only once npm ci succeeded and every command it names is there: an
# install that fails - a lockfile out of sync with its package.json, a registry
# that did not answer - leaves the tree that worked and the links into it. The
# tree an earlier bootstrap left in npm's global tree is removed last, and only
# when the pinned commands are already linked.
npm_ci_pin() { # <name> <package> [npm flags...]
  local name=$1 pkg=$2 src dir new old bins bin
  shift 2
  src=$(pin_src "$name") dir=$(pin_tree "$name") new=$dir.new old=$dir.old
  rm -rf "$new"
  mkdir -p "$new"
  install -m 644 "$src/package.json" "$src/package-lock.json" "$new/"
  again "the npm tree $name" npm_ci "$new" "$@" || {
    rm -rf "$new"
    die "npm ci installed nothing for $pkg from $src: $dir is as it was"
  }
  bins=$(jq -r --arg p "$pkg" '(.bin // empty)
      | if type == "object" then keys_unsorted[] else ($p | split("/") | last) end' \
      "$new/node_modules/$pkg/package.json" 2>/dev/null) ||
    die "npm ci left no package.json for $pkg in $new"
  [ -n "$bins" ] || die "$pkg names no command in $new"
  while IFS= read -r bin; do
    [ -n "$bin" ] || continue
    # A leading dot lets .. name a directory, which the -x test below accepts.
    [[ $bin =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || die "$pkg names an unusable command: $bin"
    [ -x "$new/node_modules/.bin/$bin" ] || die "$pkg provides no $bin in $new/node_modules/.bin"
  done <<<"$bins"
  rm -rf "$old"
  if [ -e "$dir" ]; then mv "$dir" "$old"; fi
  mv "$new" "$dir" || {
    if [ -e "$old" ]; then mv "$old" "$dir"; fi
    die "could not move the installed tree into $dir"
  }
  rm -rf "$old"
  while IFS= read -r bin; do
    [ -n "$bin" ] || continue
    ln -sfn "$dir/node_modules/.bin/$bin" "$HOME/.local/bin/$bin"
  done <<<"$bins"
  # What an earlier bootstrap left in npm's global tree is not used again.
  rm -rf "$HOME/.local/lib/node_modules/$pkg"
}

npm_ci() { # <directory> [npm flags...]
  (cd "$1" && shift && npm ci --no-fund --no-audit "$@" >/dev/null)
}

install_pi() { npm_ci_pin pi "@earendil-works/pi-coding-agent" --ignore-scripts; }
install_ctx7() { npm_ci_pin ctx7 ctx7 --ignore-scripts; }
# Its postinstall script downloads the binary; with scripts off there is none.
install_parallel() { npm_ci_pin parallel-web-cli parallel-web-cli; }
install_rust() {
  if command -v rustup >/dev/null 2>&1; then
    rustup toolchain install "$RUST_VERSION" --profile minimal >/dev/null
    rustup default "$RUST_VERSION" >/dev/null
  else
    fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/x86_64-unknown-linux-gnu/rustup-init" "$RUSTUP_SHA256" "$dl/rustup-init"
    chmod +x "$dl/rustup-init"
    "$dl/rustup-init" -y --profile minimal --default-toolchain "$RUST_VERSION" --no-modify-path >/dev/null 2>&1
  fi
  rustup target add x86_64-unknown-linux-musl --toolchain "$RUST_VERSION" >/dev/null
}
# A release carries vipune and oo ready made (libexec/tools, built once by
# release.yml on Ubuntu 24.04). They go where cargo install puts them, and stay
# only when they answer the version here: on an older glibc they do not start,
# and the host compiles them as before.
ready_made() { # <name> <found function> <version>
  local from=$root/libexec/tools/$1 to=${CARGO_HOME:-$HOME/.cargo}/bin/$1
  [ -x "$from" ] || return 1
  mkdir -p "${to%/*}" && install -m 755 "$from" "$to" || return 1
  [ "$("$2" 2>/dev/null)" = "$3" ] && return 0
  echo "bootstrap: the release's $1 does not start here; compiling it"
  rm -f "$to"
  return 1
}
# --force: a binary a release put there is not cargo's, and cargo refuses to
# write over one it did not install.
install_vipune() {
  ready_made vipune found_vipune "$VIPUNE_VERSION" ||
    again "vipune $VIPUNE_VERSION" cargo install vipune --version "$VIPUNE_VERSION" --locked --quiet --force
}
install_oo() {
  ready_made oo found_oo "$OO_VERSION" ||
    again "double-o $OO_VERSION" cargo install double-o --version "$OO_VERSION" --locked --quiet --force
}
install_cbm() {
  # Its installer refuses a group- or world-writable install directory, and
  # the default umask on Ubuntu leaves these group-writable.
  mkdir -p "$HOME/.local/bin" "$HOME/.local/lib"
  chmod go-w "$HOME/.local" "$HOME/.local/bin" "$HOME/.local/lib"
  # The installer script from the release's tag, verified here; it in turn
  # checks the archive against the release's own checksum list.
  fetch "https://raw.githubusercontent.com/DeusData/codebase-memory-mcp/v$CBM_VERSION/install.sh" "$CBM_INSTALLER_SHA256" "$dl/cbm-install.sh"
  # --skip-config: install.sh registers the server with Pi (host/pi/mcp.json).
  # The installer downloads the archive, so a break runs the verified script again.
  again "codebase-memory-mcp $CBM_VERSION" \
    env CBM_DOWNLOAD_URL="https://github.com/DeusData/codebase-memory-mcp/releases/download/v$CBM_VERSION" \
    bash "$dl/cbm-install.sh" --skip-config >/dev/null
}
# git's words in $why name the repository, and its address may hold a password or, alone
# before the @, a token: the console takes it out.
rukas_reason() {
  why=$(PI_RUKAS_REPO=$PI_RUKAS_REPO "$(console_of)" rukas reason <<<"$why") || why="its reason is not shown"
}
install_rukas() {
  local dir=$TEHAS_HOME/repos/pi-rukas agent=$HOME/.pi/agent log=$TEHAS_HOME/tmp/pi-rukas-install.log why role skill link
  local loads=$agent/extensions/pi-rukas
  if [ -e "$loads" ] && [ ! -L "$loads" ]; then
    die "$loads is no link, and Pi has to load pi-rukas from there: move it away and run ./bootstrap.sh user again"
  fi
  if [ -d "$dir/.git" ]; then
    # A clone made before the repository changed still points at the old one.
    why=$(rukas_git remote set-url origin "$PI_RUKAS_REPO" 2>&1) ||
      { rukas_reason; die "cannot point the pi-rukas clone in $dir at the repository of PI_RUKAS_REPO: ${why:-git gave no reason}"; }
    # --force: upstream re-points a release tag now and then, and git refuses
    # one that would move a tag the clone already has. The clone is only a copy
    # of upstream, so its tags follow upstream. Git's own words are the report.
    again "the pi-rukas tags" with_why rukas_git fetch --tags --force origin ||
      { rukas_reason; die "git fetch --tags --force failed for the pi-rukas clone in $dir: ${why:-git gave no reason}"; }
  else
    mkdir -p "$TEHAS_HOME/repos"
    why=$(git clone --tags "$PI_RUKAS_REPO" "$dir" 2>&1) ||
      { rukas_reason; die "git clone failed for the repository of PI_RUKAS_REPO in $dir: ${why:-git gave no reason}"; }
  fi
  # A release's pin may be on no tag or branch upstream any more.
  # It asks upstream only when the clone does not hold the commit already.
  again "pi-rukas $rukas_want" with_why "$(console_of)" rukas fetch "$dir" "$rukas_want" || die "$why"
  # From here to the last line Pi finds no pi-rukas (found_rukas).
  why=$(rm -f "$loads" 2>&1) || die "cannot take away the link $loads: $why"
  why=$(rukas_git checkout -q "$rukas_want" 2>&1) ||
    die "git checkout of $rukas_want failed in the pi-rukas clone in $dir: ${why:-git gave no reason}"
  why=$(rukas_git rev-parse HEAD 2>&1) || true
  [ "$why" = "$rukas_want" ] || die "the pi-rukas clone in $dir is on ${why:-no commit}, not on $rukas_want"
  rukas_git diff --quiet HEAD ||
    die "files of the pi-rukas clone in $dir are not those of $rukas_want: move the clone away and run ./bootstrap.sh user again"
  # The steps the base image takes (host/sandbox/base.Dockerfile), the same for
  # 2.2.0, the last pi-rukas with an installer of its own, and for a later one.
  # That installer could also move the clone to another release; nothing here
  # does, and step asks for the commit once more at the end.
  (cd "$dir" && rm -rf dist/prompts &&
    PI_ENSEMBLE_BASE=$dir PROMPTS_DIR=$dir/dist/prompts bash build.sh standard &&
    for role in developer explore code-review-specialist; do
      [ -s "dist/prompts/standard/$role.md" ] || { echo "build.sh did not write dist/prompts/standard/$role.md"; exit 1; }
    done &&
    cd extension && bun install --frozen-lockfile && bun run build:aot) >"$log" 2>&1 ||
    die "pi-rukas $rukas_want did not build in $dir, see $log"
  # A link for each skill of this commit, and none to a skill it no longer has.
  # A folder of the person's own that has a skill's name stays; the link to that
  # skill that pi-rukas's own installer put inside it goes. Last the one link Pi
  # loads the extension by, its bundles.
  why=$(mkdir -p "$agent/extensions" "$agent/skills" 2>&1 &&
    find "$agent/skills" -maxdepth 2 -xtype l -lname "$dir/skill/*" -delete 2>&1) ||
    die "cannot link pi-rukas into $agent: ${why:-no reason given}"
  for skill in "$dir"/skill/*/; do
    skill=${skill%/}
    link=$agent/skills/${skill##*/}
    if [ -d "$link" ] && [ ! -L "$link" ]; then
      [ "$(readlink "$link/${skill##*/}")" != "$skill" ] || rm -f "$link/${skill##*/}"
      echo "bootstrap: $link is a folder of your own, so pi-rukas's skill of that name is not linked"
      continue
    fi
    why=$(ln -sfnT "$skill" "$link" 2>&1) || die "cannot link a skill of pi-rukas: $why"
  done
  why=$(ln -sfnT "$dir/extension/aot" "$loads" 2>&1) || die "cannot link pi-rukas: $why"
}

# step for a pinned tool: present means the version is right and the tree under
# tools/npm is the one versions.env records. A host that already had the version
# from an unpinned bootstrap has to get the tree, or the pin never lands there.
step_npm() { # <name> <found function> <version> <lockfile sha256> <install function>
  local name=$1 found
  found=$("$2")
  if [ "$found" = "$3" ] && pin_installed "$1" "$4"; then
    echo "bootstrap: $name $3 is present"
    return 0
  fi
  if [ "$found" = "$3" ]; then
    echo "bootstrap: reinstalling $name $3 from host/npm/$1: $(pin_tree "$1") is not the pinned tree"
  else
    echo "bootstrap: installing $name $3${found:+ (replacing $found)}"
  fi
  "$5"
  found=$("$2")
  [ "$found" = "$3" ] || die "$name is ${found:-missing} after installing, expected $3"
  pin_installed "$1" "$4" ||
    die "$name is at $3 but $(pin_tree "$1") is not the tree recorded in host/versions.env"
}

do_user() {
  [ "$(id -u)" != 0 ] || die "the user part must not run as root"
  supported
  home_paths
  instance_rukas || exit 78
  for tool in docker git jq curl unzip; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is missing: run 'sudo ./bootstrap.sh root $(id -un)' first"
  done
  dl=$TEHAS_HOME/tmp/dl
  check_pins
  mkdir -p "$TEHAS_HOME/bin" "$TEHAS_HOME/tools" "$TEHAS_HOME/repos" "$dl" "$HOME/.local/bin"
  step node found_node "$NODE_VERSION" install_node
  step jq found_jq "$JQ_VERSION" install_jq
  step tsc found_tsc "$TSC_VERSION" install_tsc
  step bun found_bun "$BUN_VERSION" install_bun
  step_npm pi found_pi "$PI_VERSION" "$PI_LOCK_SHA256" install_pi
  step_npm ctx7 found_ctx7 "$CTX7_VERSION" "$CTX7_LOCK_SHA256" install_ctx7
  step_npm parallel-web-cli found_parallel "$PARALLEL_CLI_VERSION" "$PARALLEL_CLI_LOCK_SHA256" install_parallel
  step rust found_rust "$RUST_VERSION" install_rust
  step vipune found_vipune "$VIPUNE_VERSION" install_vipune
  step oo found_oo "$OO_VERSION" install_oo
  step codebase-memory-mcp found_cbm "$CBM_VERSION" install_cbm
  local rc=0
  rukas_want=$(rukas_head) || rc=$?
  case $rc in
    0) step pi-rukas found_rukas "$rukas_want" install_rukas ;;
    2) echo "bootstrap: pi-rukas waits for install.sh, then run ./bootstrap.sh user again" ;;
    *) die "$rukas_want" ;;
  esac
  # The image cycles run follows the clone, or health says it is behind: built
  # only when it is not on the commit followed. A first bootstrap has no
  # install yet, so no build.sh, and install.sh builds it. Nor does an
  # installed home of another release: its build.sh checks the tools against
  # its own versions.env, not the ones this run installed.
  if [ "$rc" = 0 ] && [ -x "$TEHAS_HOME/sandbox/build.sh" ]; then
    if [ -f "$TEHAS_HOME/versions.env" ] && ! cmp -s "$TEHAS_HOME/versions.env" "$root/host/versions.env"; then
      echo "bootstrap: the installed tehas is another release; install.sh builds the sandbox image"
    else
      "$TEHAS_HOME/sandbox/build.sh" --if-moved ||
        die "the sandbox image did not follow pi-rukas to $rukas_want; run $TEHAS_HOME/sandbox/build.sh --if-moved when the lines above are dealt with"
    fi
  fi
  echo "bootstrap: user part done"
}

case "${1:-}" in
  root) shift; do_root "$@" ;;
  plugins) shift; do_plugins "$@" ;;
  adapter-unit) shift; do_adapter_unit "$@" ;;
  slice) shift; do_slice "$@" ;;
  user) do_user ;;
  dev) shift; do_dev "$@" ;;
  clock) shift; do_clock "$@" ;;
  check) do_check ;;
  *)
    # the header's usage block, from its first line to the check line
    sed -n '2,65p' "$0" | sed 's/^# \{0,1\}//'
    exit 64
    ;;
esac
