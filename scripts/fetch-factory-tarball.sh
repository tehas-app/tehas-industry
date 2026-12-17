#!/usr/bin/env bash
# Fetch the factory's release tarball the adapter host's pin names, and
# verify it: its hash is the pin's and its signature is tehas's own, with
# the trusted comment that names this file of this tag. The release
# workflow calls this before the pack, and the pack only ever holds bytes
# tehas signed.
#
#   scripts/fetch-factory-tarball.sh PIN KEY OUT [BASE]
#
# PIN is vendor/tehas-adapter.pin: its tag line names the factory's release
# and its release line names the file and its hash. KEY is the vendored
# release key, vendor/tehas/host/release/minisign.pub. OUT is the folder the
# file goes into. BASE defaults to the factory's releases on GitHub, and the
# file is fetched at BASE/TAG/FILE with its .minisig beside it. The path of
# the verified file is appended to GITHUB_ENV as TEHAS_TARBALL, which is how
# the pack reaches it. The release's own checks hold this file's laws on a
# fixture signature and pass a local folder as BASE.
#
# Exit: 0 fetched and verified, 64 a bad argument, 1 a refusal.
set -euo pipefail

[ $# -ge 3 ] && [ $# -le 4 ] || { sed -n '2,15p' "$0" >&2; exit 64; }
pin=$1 key=$2 out=$3
base=${4:-https://github.com/tehas-app/tehas-factory/releases/download}
[ -n "${GITHUB_ENV:-}" ] ||
  { echo "GITHUB_ENV is not set: only the release run calls this" >&2; exit 64; }
tag=$(sed -n 's/^tag //p' "$pin")
file=$(sed -n 's/^release [^ ]* //p' "$pin")
want=$(sed -n 's/^release \([^ ]*\) .*/\1/p' "$pin")
[ -n "$tag" ] && [ -n "$file" ] && [ -n "$want" ] ||
  { echo "$pin names no release" >&2; exit 1; }
url=$base/$tag/$file
case $base in https://* | file://*) ;; *) echo "not a fetched base: $base" >&2; exit 64 ;; esac
mkdir -p "$out"
curl -fsSL --proto '=https,file' --tlsv1.2 --retry 3 --retry-all-errors -o "$out/$file" "$url"
curl -fsSL --proto '=https,file' --tlsv1.2 --retry 3 --retry-all-errors -o "$out/$file.minisig" "$url.minisig"
printf '%s  %s\n' "$want" "$out/$file" | sha256sum -c --quiet --status ||
  { echo "$file: its hash is not the pin's" >&2; exit 1; }
minisign -V -p "$key" -m "$out/$file" -x "$out/$file.minisig" |
  grep -qx "Trusted comment: tehas $tag $file" ||
  { echo "$file: tehas did not sign it as $tag's" >&2; exit 1; }
echo "TEHAS_TARBALL=$out/$file" >>"$GITHUB_ENV"
