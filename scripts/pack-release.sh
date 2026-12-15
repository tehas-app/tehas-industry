#!/usr/bin/env bash
# Pack one architecture of a release: the programs and the workshop's skills
# in a tarball, and its sha256 file named as the release has it.
#
#   scripts/pack-release.sh TAG DIST ARCH INDUSTRY GATEWAY WORKSHOP MCP MILLWRIGHT FLEET
#
# TAG is vX.Y.Z, vX.Y.Z-alpha.N, vX.Y.Z-beta.N or vX.Y.Z-rc.N, DIST the directory the assets go to, ARCH x86_64 or
# aarch64, INDUSTRY, GATEWAY, WORKSHOP, MCP, MILLWRIGHT and FLEET the
# built programs. FLEET, industry-fleet, is the laptop's: a host does
# not install it. industry-wizard is packed beside them from deploy/gone: a
# stub, since the upgrade of industry 2.0 installs it by name and stops
# without it (tehas-app/tehas-industry#2868).
# The programs packed are the ones crates/industry/src/release-programs
# lists, which the upgrade reads too: a program staged here and not in the
# list, or listed and not staged, stops the pack.
# The skills are the ones crates/industry/src/workshop-skills lists, from
# skills/, under skills/ in the tarball. The signature is the release
# workflow's.
#
# Exit: 0 packed, 64 a bad argument, 1 a failure.
set -euo pipefail

[ $# -eq 9 ] || { sed -n '2,21p' "$0" >&2; exit 64; }
tag=$1 dist=$2 arch=$3
# A release or a pre-release, the shape release.yml takes.
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.(0|[1-9][0-9]*))?$ ]] || { echo "not a release tag: $tag" >&2; exit 64; }
case $arch in x86_64 | aarch64) ;; *) echo "not an architecture: $arch" >&2; exit 64 ;; esac
root=$(cd "$(dirname "$0")/.." && pwd)
# std4's R13, as the written departure of tehas-app/tehas-industry#2438
# says: a release candidate and a final ride the property tests of the
# page models run at their larger numbers, a step of the gate. A step that
# fails stops the release run at the gate itself; a step taken out of the
# gate is refused here, before a byte of a pack is made. An alpha and a
# beta ride the written departure and are held to nothing here.
case $tag in
  *-alpha.[0-9]* | *-beta.[0-9]*) ;;
  *)
    grep -q 'the property tests at their larger numbers' "$root/scripts/verify.sh" || {
      echo "refusing $tag: scripts/verify.sh has no step running the property tests at their larger numbers" >&2
      exit 1
    }
    ;;
esac

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
install -m 0755 "$4" "$stage/industry"
install -m 0755 "$5" "$stage/industry-gateway"
install -m 0755 "$6" "$stage/industry-workshop"
install -m 0755 "$7" "$stage/industry-mcp"
install -m 0755 "$8" "$stage/industry-millwright"
install -m 0755 "$9" "$stage/industry-fleet"
install -m 0755 "$root/deploy/gone/industry-wizard" "$stage/industry-wizard"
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
