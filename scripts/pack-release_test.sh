#!/usr/bin/env bash
# The release's own checks, run by the release workflow before it signs:
# the install script carries the release key, and a pack has the
# programs, the workshop's skills and no other, and a hash that holds.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
key=$(sed -n 2p "$root/deploy/minisign.pub")
grep -qx "KEY=$key" "$root/deploy/install" || { echo "deploy/install does not carry deploy/minisign.pub's key" >&2; exit 1; }
sh -n "$root/deploy/install"

fail() {
  echo "pack-release: $1" >&2
  exit 1
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for p in a b c d e f g; do printf '%s\n' "$p" >"$tmp/$p"; done
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/dist" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" >/dev/null
tarball=$tmp/dist/industry-v0.0.1-linux-x86_64.tar.gz
(cd "$tmp/dist" && sha256sum -c industry-v0.0.1-linux-x86_64.tar.gz.sha256 >/dev/null)
tar -tzf "$tarball" >"$tmp/list"
# The names the upgrade reads too, so a program packed here is one it knows.
grep -v '^#' "$root/crates/industry/src/release-programs" | while read -r p _; do
  [ -z "$p" ] || echo "$p"
done >"$tmp/programs"
[ -s "$tmp/programs" ] || fail "crates/industry/src/release-programs names no program"
while read -r p; do
  grep -qx "$p" "$tmp/list" || fail "no $p in the pack"
done <"$tmp/programs"
mkdir "$tmp/x"
tar -xzf "$tarball" -C "$tmp/x"
[ "$(cat "$tmp/x/industry-workshop")" = c ] && [ "$(cat "$tmp/x/industry-mcp")" = d ] &&
  [ "$(cat "$tmp/x/industry-millwright")" = e ] && [ "$(cat "$tmp/x/industry-wizard")" = f ] &&
  [ "$(cat "$tmp/x/industry-fleet")" = g ] ||
  fail "the programs are not where they were given"
grep -v '^#' "$root/crates/industry/src/workshop-skills" | grep . | sort >"$tmp/want"
(cd "$tmp/x/skills" && printf '%s\n' *) | grep -vx COMMIT | sort >"$tmp/got"
[ "$(cat "$tmp/x/skills/COMMIT")" = "$(git -C "$root" rev-parse HEAD)" ] ||
  fail "the skills do not name the commit they came from"
cmp -s "$tmp/want" "$tmp/got" || fail "the skills packed are not the workshop's: $(tr '\n' ' ' <"$tmp/got")"
while read -r s; do
  diff -r "$root/skills/$s" "$tmp/x/skills/$s" >/dev/null || fail "skills/$s is not packed as it is"
done <"$tmp/want"
if grep -v '^skills/' "$tmp/list" | grep -vqxF -f "$tmp/programs"; then
  fail "the pack has more than the programs and the skills"
fi
for tag in v0.0.1-alpha.1 v0.0.1-beta.1 v0.0.1-rc.12; do
  "$root/scripts/pack-release.sh" "$tag" "$tmp/pre" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" >/dev/null ||
    fail "the pre-release $tag was not packed"
  [ -f "$tmp/pre/industry-$tag-linux-x86_64.tar.gz" ] || fail "the pre-release $tag is not named by its tag"
done
for tag in v0.0.1-alpha v0.0.1-beta v0.0.1-beta1 v0.0.1-alpha.01 v0.0.1-rc.01 v0.0.1-dev.1 v0.0.1+build v0.0.1-rc.1.1; do
  if "$root/scripts/pack-release.sh" "$tag" "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" 2>/dev/null; then
    fail "the tag $tag was packed"
  fi
done
if "$root/scripts/pack-release.sh" 0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" 2>/dev/null; then
  fail "a tag without v was packed"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" i686 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" 2>/dev/null; then
  fail "an architecture other than x86_64 and aarch64 was packed"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" 2>/dev/null; then
  fail "a pack without the workshop's programs was made"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" 2>/dev/null; then
  fail "a pack without the wizard was made"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" 2>/dev/null; then
  fail "a pack without industry-fleet was made"
fi
# Seven programs and no more: 1.x's industry-concierge and industry-patrol
# are not packed.
printf 'h\n' >"$tmp/h"
st=0
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/eight" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" "$tmp/h" 2>/dev/null || st=$?
[ "$st" = 64 ] || fail "an eighth program was not refused with 64: $st"
[ ! -e "$tmp/eight" ] || fail "an eighth program left a pack"
# The gate's property step is a condition of an rc and of a final
# (tehas-app/tehas-industry#2438): one fake tree whose gate holds no such
# step, and the same tree once it does. An alpha and a beta are held to
# nothing there.
fake=$tmp/fake
mkdir -p "$fake/scripts" "$fake/crates/industry/src" "$fake/skills/one"
cp "$root/scripts/pack-release.sh" "$fake/scripts/pack-release.sh"
printf 'industry\nindustry-gateway\nindustry-workshop\nindustry-mcp\nindustry-millwright\nindustry-wizard\nindustry-fleet\n' \
  >"$fake/crates/industry/src/release-programs"
printf 'one\n' >"$fake/crates/industry/src/workshop-skills"
printf 'one skill\n' >"$fake/skills/one/SKILL.md"
git -C "$fake" init -q
git -C "$fake" -c user.email=t@example.com -c user.name=Test commit -qm empty --allow-empty
nogate="a gate with no property step"
gate='step "the property tests at their larger numbers (node)"'
pack() { # tag gate-line dist-suffix
  printf '%s\n' "$2" >"$fake/scripts/verify.sh"
  "$fake/scripts/pack-release.sh" "$1" "$tmp/fake-dist-$3" x86_64 \
    "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" >/dev/null
}
for tag in v9.9.9-rc.1 v9.9.9; do
  if pack "$tag" "$nogate" "$tag" 2>/dev/null; then
    fail "$tag was packed with no property step in the gate"
  fi
done
for tag in v9.9.9-alpha.1 v9.9.9-beta.2; do
  pack "$tag" "$nogate" "$tag" >/dev/null ||
    fail "$tag was refused although an alpha and a beta ride the written departure"
done
for tag in v9.9.9-rc.1 v9.9.9; do
  pack "$tag" "$gate" "$tag" >/dev/null ||
    fail "$tag was refused with the gate's property step in place"
done
echo "pack-release: ok"
