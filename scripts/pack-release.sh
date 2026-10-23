#!/usr/bin/env bash
# Pack one architecture of a release: the two programs in a tarball, and
# its sha256 file named as the release has it.
#
#   scripts/pack-release.sh TAG DIST ARCH INDUSTRY GATEWAY
#
# TAG is vX.Y.Z, DIST the directory the assets go to, ARCH x86_64 or
# aarch64, INDUSTRY and GATEWAY the built programs. The signature is the
# release workflow's.
#
# Exit: 0 packed, 64 a bad argument, 1 a failure.
set -euo pipefail

[ $# -eq 5 ] || { sed -n '2,10p' "$0" >&2; exit 64; }
tag=$1 dist=$2 arch=$3 industry=$4 gateway=$5
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "not a release tag: $tag" >&2; exit 64; }
case $arch in x86_64 | aarch64) ;; *) echo "not an architecture: $arch" >&2; exit 64 ;; esac

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
install -m 0755 "$industry" "$stage/industry"
install -m 0755 "$gateway" "$stage/industry-gateway"
mkdir -p "$dist"
name=industry-$tag-linux-$arch.tar.gz
tar --owner=0 --group=0 --numeric-owner -czf "$dist/$name" -C "$stage" industry industry-gateway
(cd "$dist" && sha256sum "$name" >"$name.sha256")
echo "$dist/$name"
