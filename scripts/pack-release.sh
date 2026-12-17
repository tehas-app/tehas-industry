#!/usr/bin/env bash
# Pack one architecture of a release: the programs and the workshop's skills
# in a tarball, and its sha256 file named as the release has it.
#
#   scripts/pack-release.sh TAG DIST ARCH INDUSTRY GATEWAY WORKSHOP MCP MILLWRIGHT FLEET TEHAS
#
# TAG is vX.Y.Z, vX.Y.Z-alpha.N, vX.Y.Z-beta.N or vX.Y.Z-rc.N, DIST the directory the assets go to, ARCH x86_64 or
# aarch64, INDUSTRY, GATEWAY, WORKSHOP, MCP, MILLWRIGHT and FLEET the
# built programs. FLEET, industry-fleet, is the laptop's: a host does
# not install it. industry-wizard is packed beside them from deploy/gone: a
# stub, since the upgrade of industry 2.0 installs it by name and stops
# without it (tehas-app/tehas-industry#2868).
# TEHAS is the factory's release tarball the adapter host's program and
# component come from, checked against vendor/tehas-adapter.pin here: every
# member is compared with the pin, and the pack adds the one uncompressed
# adapter tar and the same members beside it as the package's adapter
# folder. "-" leaves both out, which is how a build without a factory
# tarball says so.
# The programs packed are the ones crates/industry/src/release-programs
# lists, which the upgrade reads too: a program staged here and not in the
# list, or listed and not staged, stops the pack.
# The skills are the ones crates/industry/src/workshop-skills lists, from
# skills/, under skills/ in the tarball. The signature is the release
# workflow's.
#
# Exit: 0 packed, 64 a bad argument, 1 a failure.
set -euo pipefail

[ $# -eq 10 ] || { sed -n '2,27p' "$0" >&2; exit 64; }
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
# The adapter host's program and component, from the factory's tarball the
# pin names. The tar is the release's one copy, uncompressed; the same
# members stand beside it in the package's adapter folder, where a host
# reads them without a tar. Each member is compared with the pin here, so
# a tarball that is not the pinned one stops the pack.
if [ "${10}" != "-" ]; then
  members=$(sed -n 's#^file [0-9a-f]* libexec/##p' "$root/vendor/tehas-adapter.pin")
  [ -n "$members" ] || { echo "vendor/tehas-adapter.pin names no files" >&2; exit 1; }
  release=$(sed -n 's/^release [^ ]* //p' "$root/vendor/tehas-adapter.pin")
  [ -n "$release" ] || { echo "vendor/tehas-adapter.pin names no release" >&2; exit 1; }
  [ "$(basename "${10}")" = "$release" ] || {
    echo "$(basename "${10}") is not the pinned factory tarball $release" >&2; exit 1;
  }
  want=$(sed -n 's/^release \([^ ]*\) .*/\1/p' "$root/vendor/tehas-adapter.pin")
  got=$(sha256sum "${10}" | cut -d' ' -f1)
  [ "$got" = "$want" ] || { echo "$release: sha256 $got is not the pin's $want" >&2; exit 1; }
  top=${release%.tar.gz}
  unpack=$(mktemp -d)
  trap 'rm -rf "$stage" "$unpack"' EXIT
  tar -xzf "${10}" -C "$unpack"
  [ -d "$unpack/$top" ] || { echo "$release: no $top inside it" >&2; exit 1; }
  # Each member against its pin line, and no member of the pin missing.
  for f in $members; do
    hash=$(sed -n "s#^file \([0-9a-f]*\) libexec/$f\$#\1#p" "$root/vendor/tehas-adapter.pin")
    [ -n "$hash" ] || { echo "the pin names no file line for libexec/$f" >&2; exit 1; }
    [ -f "$unpack/$top/libexec/$f" ] || { echo "$release: no libexec/$f inside it" >&2; exit 1; }
    got=$(sha256sum "$unpack/$top/libexec/$f" | cut -d' ' -f1)
    [ "$got" = "$hash" ] || { echo "$release: libexec/$f is $got, the pin says $hash" >&2; exit 1; }
  done
  # The package's adapter folder: the same members, laid out as the host
  # keeps them, beside the one tar.
  cp -R "$unpack/$top/libexec" "$stage/adapter"
  tarmembers=()
  tarroot=$unpack/tarroot
  mkdir -p "$tarroot"
  for f in $members; do
    d="$tarroot/$(dirname "$f")"
    [ "$d" = "$tarroot" ] || mkdir -p "$d"
    cp "$unpack/$top/libexec/$f" "$tarroot/$f"
    tarmembers+=("$f")
  done
  # The one uncompressed tar the release carries: no compression, so the
  # bytes of each member read back as they were packed. The members in a
  # sorted order, so the pack of a commit is the bytes of that commit.
  order=$(printf '%s\n' "${tarmembers[@]}" | LC_ALL=C sort)
  tar --owner=0 --group=0 --numeric-owner --format=ustar --no-recursion \
    -cf "$stage/industry-adapter-files" -C "$tarroot" $order
fi
# Which skills these are, so a shift can say so.
git -C "$root" rev-parse HEAD >"$stage/skills/COMMIT"
mkdir -p "$dist"
name=industry-$tag-linux-$arch.tar.gz
packed=$programs
[ -f "$stage/industry-adapter-files" ] && packed="$packed industry-adapter-files adapter"
# Owned by root and not writable by others whatever the checkout's umask,
# as they land on the host.
tar --owner=0 --group=0 --numeric-owner --mode='u+rwX,go+rX,go-w' --sort=name \
  -czf "$dist/$name" -C "$stage" $packed skills
(cd "$dist" && sha256sum "$name" >"$name.sha256")
echo "$dist/$name"
