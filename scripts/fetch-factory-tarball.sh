#!/usr/bin/env bash
# Fetch the factory's release tarball a pin names, and verify it: its
# signature is tehas's own, with the trusted comment that names this file
# of this tag, and, when the pin holds a release line, its hash is the
# pin's. The release workflow calls this before the pack, and the pack only
# ever holds bytes tehas signed.
#
#   scripts/fetch-factory-tarball.sh PIN KEY OUT [BASE]
#
# PIN is vendor/tehas-adapter.pin or vendor/tehas-front.pin. The adapter's
# pin names the file and its hash in its release line. The front's pin has
# no release line: the tarball is then the one of the tag line, and its
# hash is held by no pin, only by the member line the pack weighs inside
# it, so this checks the signature and leaves the bytes to the pack
# (tehas-app/tehas-industry#3101). KEY is the vendored release key,
# vendor/tehas/host/release/minisign.pub. OUT is the folder the file goes
# into. BASE defaults to the factory's releases on GitHub, and the file is
# fetched at BASE/TAG/FILE with its .minisig beside it. The path of the
# verified file is appended to GITHUB_ENV as TEHAS_TARBALL, or as
# FRONT_TARBALL for a pin without a release line, which is how the pack
# reaches it. The release's own checks hold this file's laws on a fixture
# signature and pass a local folder as BASE.
#
# Exit: 0 fetched and verified, 64 a bad argument, 1 a refusal.
set -euo pipefail

[ $# -ge 3 ] && [ $# -le 4 ] || { sed -n '2,21p' "$0" >&2; exit 64; }
pin=$1 key=$2 out=$3
base=${4:-https://github.com/tehas-app/tehas-factory/releases/download}
[ -n "${GITHUB_ENV:-}" ] ||
  { echo "GITHUB_ENV is not set: only the release run calls this" >&2; exit 64; }
tag=$(sed -n 's/^tag //p' "$pin")
file=$(sed -n 's/^release [^ ]* //p' "$pin")
want=$(sed -n 's/^release \([^ ]*\) .*/\1/p' "$pin")
[ -n "$tag" ] || { echo "$pin names no tag" >&2; exit 1; }
if [ -n "$file" ]; then
  [ -n "$want" ] || { echo "$pin names no release" >&2; exit 1; }
  named=TEHAS_TARBALL
else
  # The front's pin: the tarball of the tag line, named as the factory
  # names its packages, its bytes weighed inside by the pack.
  file=tehas-$tag-linux-x86_64.tar.gz
  want=
  named=FRONT_TARBALL
fi
url=$base/$tag/$file
case $base in https://* | file://*) ;; *) echo "not a fetched base: $base" >&2; exit 64 ;; esac
mkdir -p "$out"
curl -fsSL --proto '=https,file' --tlsv1.2 --retry 3 --retry-all-errors -o "$out/$file" "$url"
curl -fsSL --proto '=https,file' --tlsv1.2 --retry 3 --retry-all-errors -o "$out/$file.minisig" "$url.minisig"
if [ -n "$want" ]; then
  printf '%s  %s\n' "$want" "$out/$file" | sha256sum -c --quiet --status ||
    { echo "$file: its hash is not the pin's" >&2; exit 1; }
fi
minisign -V -p "$key" -m "$out/$file" -x "$out/$file.minisig" |
  grep -qx "Trusted comment: tehas $tag $file" ||
  { echo "$file: tehas did not sign it as $tag's" >&2; exit 1; }
echo "$named=$out/$file" >>"$GITHUB_ENV"
