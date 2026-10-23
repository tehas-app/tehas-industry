#!/usr/bin/env bash
# The release's own checks, run by the release workflow before it signs:
# the install script carries the release key, and a pack has the two
# programs and a hash that holds.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
key=$(sed -n 2p "$root/deploy/minisign.pub")
grep -qx "KEY=$key" "$root/deploy/install" || { echo "deploy/install does not carry deploy/minisign.pub's key" >&2; exit 1; }
sh -n "$root/deploy/install"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
printf 'a\n' >"$tmp/a"
printf 'b\n' >"$tmp/b"
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/dist" x86_64 "$tmp/a" "$tmp/b" >/dev/null
(cd "$tmp/dist" && sha256sum -c industry-v0.0.1-linux-x86_64.tar.gz.sha256 >/dev/null)
[ "$(tar -tzf "$tmp/dist/industry-v0.0.1-linux-x86_64.tar.gz" | sort | tr '\n' ' ')" = "industry industry-gateway " ]
if "$root/scripts/pack-release.sh" 0.0.1 "$tmp/x" x86_64 "$tmp/a" "$tmp/b" 2>/dev/null; then
  echo "a tag without v was packed" >&2
  exit 1
fi
echo "pack-release: ok"
