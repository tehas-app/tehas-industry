#!/usr/bin/env bash
# Pack one architecture of a release: the programs and the workshop's skills
# in a tarball, and its sha256 file named as the release has it.
#
#   scripts/pack-release.sh TAG DIST ARCH INDUSTRY GATEWAY WORKSHOP MCP MILLWRIGHT CONCIERGE WIZARD FLEET PATROL
#
# TAG is vX.Y.Z, DIST the directory the assets go to, ARCH x86_64 or
# aarch64, INDUSTRY, GATEWAY, WORKSHOP, MCP, MILLWRIGHT, CONCIERGE, WIZARD and
# FLEET and PATROL the built programs. FLEET, industry-fleet, is the laptop's: a host does
# not install it. PATROL, industry-patrol, is the night guard's: the host
# pushes it into the workshop's container. WORKSHOP goes in as industry-foreman too, its name before
# the rename, for one release: a host's upgrade runs the program it has,
# which puts the names it knows in place. industry-chat, the name before
# that, is no longer carried (docs/plans/2026-11-07-workshop-rename.md).
# The programs packed are the ones crates/industry/src/release-programs
# lists, which the upgrade reads too: a program staged here and not in the
# list, or listed and not staged, stops the pack.
# The skills are the ones crates/industry/src/workshop-skills lists, from
# skills/, under skills/ in the tarball. The signature is the release
# workflow's.
#
# Exit: 0 packed, 64 a bad argument, 1 a failure.
set -euo pipefail

[ $# -eq 12 ] || { sed -n '2,22p' "$0" >&2; exit 64; }
tag=$1 dist=$2 arch=$3
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "not a release tag: $tag" >&2; exit 64; }
case $arch in x86_64 | aarch64) ;; *) echo "not an architecture: $arch" >&2; exit 64 ;; esac
root=$(cd "$(dirname "$0")/.." && pwd)

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
install -m 0755 "$4" "$stage/industry"
install -m 0755 "$5" "$stage/industry-gateway"
install -m 0755 "$6" "$stage/industry-workshop"
install -m 0755 "$6" "$stage/industry-foreman"
install -m 0755 "$7" "$stage/industry-mcp"
install -m 0755 "$8" "$stage/industry-millwright"
install -m 0755 "$9" "$stage/industry-concierge"
install -m 0755 "${10}" "$stage/industry-wizard"
install -m 0755 "${11}" "$stage/industry-fleet"
install -m 0755 "${12}" "$stage/industry-patrol"
programs=$(grep -v '^#' "$root/crates/industry/src/release-programs" | while read -r p _; do [ -z "$p" ] || echo "$p"; done)
for p in $programs; do
  [ -f "$stage/$p" ] || { echo "release-programs names $p, which is not packed" >&2; exit 1; }
done
for f in "$stage"/*; do
  printf '%s\n' "$programs" | grep -qx "$(basename "$f")" ||
    { echo "$(basename "$f") is packed but not in release-programs" >&2; exit 1; }
done
mkdir "$stage/skills"
grep -v '^#' "$root/crates/industry/src/workshop-skills" | grep . | while read -r s; do
  [ -f "$root/skills/$s/SKILL.md" ] || { echo "skills/$s: no SKILL.md" >&2; exit 1; }
  cp -R "$root/skills/$s" "$stage/skills/"
done
# Which skills these are, so a shift can say so.
git -C "$root" rev-parse HEAD >"$stage/skills/COMMIT"
mkdir -p "$dist"
name=industry-$tag-linux-$arch.tar.gz
# Owned by root and not writable by others whatever the checkout's umask,
# as they land on the host.
tar --owner=0 --group=0 --numeric-owner --mode='u+rwX,go+rX,go-w' --sort=name \
  -czf "$dist/$name" -C "$stage" $programs skills
(cd "$dist" && sha256sum "$name" >"$name.sha256")
echo "$dist/$name"
