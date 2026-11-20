#!/usr/bin/env bash
# Loads one factory's settings for the millwright scripts. Sourced, not run.
#
# The local settings are a file, never committed: they name hosts and keys.
#   ${MW_FACTORY_FILE:-${MW_CONFIG_DIR:-$HOME/.config/millwright}/$MW_FACTORY.env}
# It may set MW_SETTINGS_DIR, the factory's folder in a local clone of the
# industry's settings repository. Then $MW_SETTINGS_DIR/millwright.env is
# loaded first and the local file again after it, so a local value wins.
#
# Every factory sets, in one file or the other,
#   MW_INDUSTRY=<name>     the industry that runs it; scopes the memory
#   MW_FACTORY=<name>      the factory; scopes the memory
#   MW_ADAPTER=<name>      adapters/<name>/factory.sh speaks to it
#   MW_REPO=owner/name     the repository its work comes from
# and whatever its adapter's README asks for. Optional, checked when set:
#   MW_RESERVED="51 250-257"   issues the millwright never queues or edits
#   MW_TRAITS="lang=rust shape=cli ..."
#                              the project's traits; the words are in
#                              traits/README.md
#   MW_REACH=ssh|mcp       how the adapter reaches the factory: over SSH as
#                          its user, or its read-only MCP server (ssh unset)
#   MW_GRANT=owner|millwright
#                          what the millwright may start: what an owner's
#                          account may, or only what tehas's millwright
#                          grant lets its own login do (owner unset)
#   MW_STALE_HOURS=<1-720>  how long a ticket goes untouched before it is
#                          abandoned (12 unset)
#   MW_MILLWRIGHT_LOGIN=<login>
#                          the millwright's own login, <name> or <slug>[bot];
#                          its touches do not keep a ticket from going stale
#   MW_FEED=0|1            whether tehas's feed is on, so that the grant lets
#                          the millwright give an issue a person wrote its
#                          first ready (0 unset). The chat sets it from the
#                          factory's instance.env; no file needs to.
#   MW_AUDIT_AGENT=<command>
#                          the harness's headless run an audit's agent starts
#                          with (`pi -p`), through `scripts/audit-agent`;
#                          no audit runs without it
#   MW_AUDIT_AGENT_KEEP="<path> ..."
#                          the agent's install and model login, absolute or
#                          under the home, shown to it read-only in its
#                          sandbox; one that holds a credential is refused
#   MW_AUDIT_AGENT_ENV="<name> ..."
#                          the variables of the pass passed on to an audit's
#                          agent beside PATH, HOME, the locale and terminal
#                          ones: its model's login and endpoint. A forge
#                          variable, an MW_ one or a *_FILE one is refused
#   MW_FACTORY_LOGIN=<login>
#                          the login the factory opens its pull requests as,
#                          <slug>[bot] for an App. The chat sets it to the
#                          industry's app, which the factory acts as. The
#                          verbs that need it stop with 78 without it.
#
# MW_MCP_URL and MW_MCP_KEY_FILE may come from the environment as well as the
# files. The chat exports the pair of its own factory, and a session loads
# other factories too, so an inherited pair is kept only for the factory its
# key file is for: a key file named INDUSTRY_MCP_KEY_<FACTORY>, the name
# industry's secrets give it, or <factory>.mcp-key. Another factory's pair is
# dropped, and this factory's key is taken from beside it, under its own
# INDUSTRY_MCP_KEY_ name. A key file named for another factory than the one
# loaded stops the load with 78: the server would answer with the caller's
# name attached.
#
# Sets MW_ADAPTER_SH, the adapter's path. Returns 78 when the factory or a
# setting is missing or malformed, before anything runs.

# The trait vocabulary. traits/README.md says the same for a person; the
# tests keep the two in step.
mw_trait_shapes="hello api monolith fullstack cli library platform"

# Exit 0 when the word is key=value from the vocabulary.
mw_trait_ok() {
  local key=${1%%=*} val=${1#*=}
  [ "$key" != "$1" ] && [ -n "$val" ] || return 1
  case "$key" in
    lang) [[ $val =~ ^[a-z][a-z0-9+#_-]*$ ]] ;;
    shape) [[ " $mw_trait_shapes " == *" $val "* ]] ;;
    tests) [[ $val =~ ^[a-z0-9][a-z0-9_-]*$ ]] ;;
    gate) [ "$val" = short ] || [ "$val" = long ] ;;
    ui) [ "$val" = yes ] || [ "$val" = no ] ;;
    *) return 1 ;;
  esac
}

# Prints the words of MW_TRAITS that have no traits/<key>-<value>.md, one a
# line. Such a word is allowed, but step 0 of a pass reads nothing for it.
mw_traits_unread() {
  local d w
  d="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/traits"
  for w in ${MW_TRAITS:-}; do
    [ -r "$d/${w%%=*}-${w#*=}.md" ] || echo "$w"
  done
}

# Prints MW_RESERVED expanded, one number a line. Exit 1 on a word that is
# not a number or a range a-b with a <= b. A range is capped at 10000
# numbers: a typo should fail, not print millions of lines.
mw_reserved_expand() {
  local w a b
  for w in ${MW_RESERVED:-}; do
    if [[ $w =~ ^[1-9][0-9]{0,8}$ ]]; then
      echo "$w"
    elif [[ $w =~ ^([1-9][0-9]{0,8})-([1-9][0-9]{0,8})$ ]]; then
      a=${BASH_REMATCH[1]} b=${BASH_REMATCH[2]}
      [ "$a" -le "$b" ] && [ $((b - a)) -lt 10000 ] || return 1
      seq "$a" "$b"
    else
      return 1
    fi
  done
}

# A factory's name as settings::mcp_key_env writes it: upper case, - as _.
mw_key_suffix() {
  local s=${1^^}
  echo "${s//-/_}"
}

# The factory a key file is for, as mw_key_suffix writes it, from its name.
# Empty when the name tells none.
mw_key_owner() {
  local b=${1##*/}
  case "$b" in
    INDUSTRY_MCP_KEY_?*) echo "${b#INDUSTRY_MCP_KEY_}" ;;
    ?*.mcp-key) mw_key_suffix "${b%.mcp-key}" ;;
  esac
}

# Settles MW_MCP_URL and MW_MCP_KEY_FILE for MW_FACTORY, after the files,
# from the pair inherited (see the header). Exit 1 on a key file named for
# another factory, said on stderr by its basename only.
mw_mcp_pair() { # inherited-url inherited-key-file
  local url=$1 key=$2 own owner dir=""
  own=$(mw_key_suffix "$MW_FACTORY")
  owner=$(mw_key_owner "$key")
  if [ -n "$owner" ] && [ "$owner" != "$own" ]; then
    if [[ ${key##*/} == INDUSTRY_MCP_KEY_* ]]; then
      case "$key" in */*) dir=${key%/*} ;; *) dir=. ;; esac
    fi
    url="" key=""
  fi
  if [ -z "${MW_MCP_URL:-}" ] && [ -n "$url" ]; then
    export MW_MCP_URL=$url
  fi
  if [ -z "${MW_MCP_KEY_FILE:-}" ]; then
    if [ -n "$key" ]; then
      export MW_MCP_KEY_FILE=$key
    elif [ -n "$dir" ] && [[ $MW_FACTORY =~ ^[A-Za-z0-9][A-Za-z0-9_-]*$ ]]; then
      export MW_MCP_KEY_FILE=$dir/INDUSTRY_MCP_KEY_$own
    fi
  fi
  owner=$(mw_key_owner "${MW_MCP_KEY_FILE:-}")
  if [ -n "$owner" ] && [ "$owner" != "$own" ]; then
    echo "millwright: MW_MCP_URL is for $MW_FACTORY, but MW_MCP_KEY_FILE ${MW_MCP_KEY_FILE##*/} is another factory's key; nothing sent" >&2
    return 1
  fi
}

mw_load() {
  local f=${MW_FACTORY_FILE:-}
  if [ -z "$f" ]; then
    if [ -z "${MW_FACTORY:-}" ]; then
      echo "millwright: set MW_FACTORY (a name) or MW_FACTORY_FILE (a path)" >&2
      return 78
    fi
    f="${MW_CONFIG_DIR:-$HOME/.config/millwright}/$MW_FACTORY.env"
  fi
  if [ ! -r "$f" ]; then
    echo "millwright: no settings at $f" >&2
    return 78
  fi
  # Set aside, so what the files set can be told from what was inherited.
  local in_url=${MW_MCP_URL-} in_key=${MW_MCP_KEY_FILE-}
  unset MW_MCP_URL MW_MCP_KEY_FILE
  # Exported, so the adapter sees its own settings too.
  set -a
  # shellcheck disable=SC1090
  . "$f"
  if [ -n "${MW_SETTINGS_DIR:-}" ]; then
    MW_SETTINGS_DIR=${MW_SETTINGS_DIR/#\~/$HOME}
    if [ ! -d "$MW_SETTINGS_DIR" ] || [ ! -r "$MW_SETTINGS_DIR/millwright.env" ]; then
      set +a
      echo "millwright: MW_SETTINGS_DIR has no millwright.env: $MW_SETTINGS_DIR" >&2
      return 78
    fi
    local d=$MW_SETTINGS_DIR
    # shellcheck disable=SC1091
    . "$d/millwright.env"
    # shellcheck disable=SC1090
    . "$f"
    MW_SETTINGS_DIR=$d
  fi
  set +a
  local v w
  for v in MW_INDUSTRY MW_FACTORY MW_ADAPTER MW_REPO; do
    if [ -z "${!v:-}" ]; then
      echo "millwright: $f does not set $v" >&2
      return 78
    fi
  done
  if ! mw_mcp_pair "$in_url" "$in_key"; then
    return 78
  fi
  for w in ${MW_TRAITS:-}; do
    if ! mw_trait_ok "$w"; then
      echo "millwright: MW_TRAITS has a word outside traits/README.md: $w" >&2
      return 78
    fi
  done
  if ! mw_reserved_expand >/dev/null; then
    echo "millwright: MW_RESERVED is not numbers and ranges a-b: ${MW_RESERVED:-}" >&2
    return 78
  fi
  case "${MW_REACH:-ssh}" in
    ssh | mcp) ;;
    *) echo "millwright: MW_REACH is ssh or mcp, not ${MW_REACH}" >&2; return 78 ;;
  esac
  case "${MW_GRANT:-owner}" in
    owner | millwright) ;;
    *) echo "millwright: MW_GRANT is owner or millwright, not ${MW_GRANT}" >&2; return 78 ;;
  esac
  case "${MW_FEED:-0}" in
    0 | 1) ;;
    *) echo "millwright: MW_FEED is 0 or 1, not ${MW_FEED}" >&2; return 78 ;;
  esac
  # The free space under which a pass frees the disk (millwright-disk). 30g
  # is tehas's own default for cleaning hard.
  case "${MW_DISK_FLOOR:-30g}" in
    *[!0-9gm] | [!0-9]* | *[gm]?* | *[0-9])
      echo "millwright: MW_DISK_FLOOR is a size like 30g or 800m, not ${MW_DISK_FLOOR}" >&2
      return 78
      ;;
  esac
  local floor=${MW_DISK_FLOOR:-30g}
  case "$floor" in
    *g) MW_DISK_FLOOR_BYTES=$((10#${floor%g} * 1073741824)) ;;
    *m) MW_DISK_FLOOR_BYTES=$((10#${floor%m} * 1048576)) ;;
  esac
  export MW_DISK_FLOOR_BYTES
  if ! [[ ${MW_STALE_HOURS:-12} =~ ^[1-9][0-9]{0,2}$ ]] || [ "${MW_STALE_HOURS:-12}" -gt 720 ]; then
    echo "millwright: MW_STALE_HOURS is whole hours, 1 to 720, not ${MW_STALE_HOURS}" >&2
    return 78
  fi
  if [ -n "${MW_MILLWRIGHT_LOGIN:-}" ] &&
    ! [[ $MW_MILLWRIGHT_LOGIN =~ ^[A-Za-z0-9]([A-Za-z0-9-]{0,38})(\[bot\])?$ ]]; then
    echo "millwright: MW_MILLWRIGHT_LOGIN is <name> or <slug>[bot], not ${MW_MILLWRIGHT_LOGIN}" >&2
    return 78
  fi
  MW_ADAPTER_SH="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/adapters/$MW_ADAPTER/factory.sh"
  if [ ! -x "$MW_ADAPTER_SH" ]; then
    echo "millwright: no adapter at $MW_ADAPTER_SH" >&2
    return 78
  fi
  export MW_ADAPTER_SH
}
