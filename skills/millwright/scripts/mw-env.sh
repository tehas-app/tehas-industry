#!/usr/bin/env bash
# Loads one factory's settings for the millwright scripts. Sourced, not run.
#
# The settings are a local file, never committed: they name hosts and keys.
#   ${MW_FACTORY_FILE:-$HOME/.config/millwright/$MW_FACTORY.env}
# Every factory sets
#   MW_INDUSTRY=<name>     the industry that runs it; scopes the memory
#   MW_FACTORY=<name>      the factory; scopes the memory
#   MW_ADAPTER=<name>      adapters/<name>/factory.sh speaks to it
#   MW_REPO=owner/name     the repository its work comes from
# and whatever its adapter's README asks for.
#
# Sets MW_ADAPTER_SH, the adapter's path. Returns 78 when the factory or a
# setting is missing, before anything runs.
mw_load() {
  local f=${MW_FACTORY_FILE:-}
  if [ -z "$f" ]; then
    if [ -z "${MW_FACTORY:-}" ]; then
      echo "millwright: set MW_FACTORY (a name) or MW_FACTORY_FILE (a path)" >&2
      return 78
    fi
    f="$HOME/.config/millwright/$MW_FACTORY.env"
  fi
  if [ ! -r "$f" ]; then
    echo "millwright: no settings at $f" >&2
    return 78
  fi
  # Exported, so the adapter sees its own settings too.
  set -a
  # shellcheck disable=SC1090
  . "$f"
  set +a
  local v
  for v in MW_INDUSTRY MW_FACTORY MW_ADAPTER MW_REPO; do
    if [ -z "${!v:-}" ]; then
      echo "millwright: $f does not set $v" >&2
      return 78
    fi
  done
  MW_ADAPTER_SH="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/adapters/$MW_ADAPTER/factory.sh"
  if [ ! -x "$MW_ADAPTER_SH" ]; then
    echo "millwright: no adapter at $MW_ADAPTER_SH" >&2
    return 78
  fi
  export MW_ADAPTER_SH
}
