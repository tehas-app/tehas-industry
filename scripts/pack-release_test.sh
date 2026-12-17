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
for p in a b c d e f; do printf '%s\n' "$p" >"$tmp/$p"; done
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/dist" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" - >/dev/null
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
# The upgrade of the last 2.0 release installs every host program of its own
# list, whatever the new release carries (tehas-app/tehas-industry#2868).
grep -v '^#' "$root/crates/industry-host/tests/fixtures/release-programs-2.0" | while read -r p goes; do
  [ "$goes" != host ] || echo "$p"
done >"$tmp/two"
[ -s "$tmp/two" ] || fail "the list of the last 2.0 release names no host program"
while read -r p; do
  grep -qx "$p" "$tmp/list" || fail "no $p in the pack, which an upgrade from 2.0 installs"
done <"$tmp/two"
mkdir "$tmp/x"
tar -xzf "$tarball" -C "$tmp/x"
[ "$(cat "$tmp/x/industry-workshop")" = c ] && [ "$(cat "$tmp/x/industry-mcp")" = d ] &&
  [ "$(cat "$tmp/x/industry-millwright")" = e ] && [ "$(cat "$tmp/x/industry-fleet")" = f ] ||
  fail "the programs are not where they were given"
st=0
"$tmp/x/industry-wizard" >"$tmp/stub-out" 2>"$tmp/stub-err" || st=$?
[ "$st" = 1 ] || fail "the stub industry-wizard did not end with 1: $st"
[ ! -s "$tmp/stub-out" ] && [ "$(wc -l <"$tmp/stub-err")" = 1 ] ||
  fail "the stub industry-wizard does not say one line on standard error"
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
  "$root/scripts/pack-release.sh" "$tag" "$tmp/pre" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" - >/dev/null ||
    fail "the pre-release $tag was not packed"
  [ -f "$tmp/pre/industry-$tag-linux-x86_64.tar.gz" ] || fail "the pre-release $tag is not named by its tag"
done
for tag in v0.0.1-alpha v0.0.1-beta v0.0.1-beta1 v0.0.1-alpha.01 v0.0.1-rc.01 v0.0.1-dev.1 v0.0.1+build v0.0.1-rc.1.1; do
  if "$root/scripts/pack-release.sh" "$tag" "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" - 2>/dev/null; then
    fail "the tag $tag was packed"
  fi
done
if "$root/scripts/pack-release.sh" 0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" - 2>/dev/null; then
  fail "a tag without v was packed"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" i686 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" - 2>/dev/null; then
  fail "an architecture other than x86_64 and aarch64 was packed"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" 2>/dev/null; then
  fail "a pack without the workshop's programs was made"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" 2>/dev/null; then
  fail "a pack without industry-fleet was made"
fi
# Six programs are given and no more, then the factory's tarball or "-":
# 1.x's industry-concierge and industry-patrol are not packed, and 2.0's
# industry-wizard is the stub.
printf 'g\n' >"$tmp/g"
st=0
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/seven" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" "$tmp/g" 2>/dev/null || st=$?
[ "$st" = 64 ] || fail "an eleventh argument was not refused with 64: $st"
[ ! -e "$tmp/seven" ] || fail "an eleventh argument left a pack"
# A file that is not the pinned factory tarball stops the pack.
st=0
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/seven" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" 2>/dev/null || st=$?
[ "$st" = 1 ] || fail "a file that is not the pinned tarball was not refused with 1: $st"
# The gate's property step is a condition of an rc and of a final
# (tehas-app/tehas-industry#2438): one fake tree whose gate holds no such
# step, and the same tree once it does. An alpha and a beta are held to
# nothing there.
fake=$tmp/fake
mkdir -p "$fake/scripts" "$fake/crates/industry/src" "$fake/skills/one" "$fake/deploy"
cp -R "$root/deploy/gone" "$fake/deploy/gone"
cp "$root/scripts/pack-release.sh" "$fake/scripts/pack-release.sh"
printf 'industry\nindustry-gateway\nindustry-workshop\nindustry-mcp\nindustry-millwright\nindustry-fleet\nindustry-wizard\n' \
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
    "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" - >/dev/null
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
# The adapter host's files: the pack takes them from the factory's tarball
# the pin names, compares every member with the pin, and carries them as
# the one uncompressed tar and as the package's adapter folder.
sha() { sha256sum "$1" | cut -d' ' -f1; }
tb=$tmp/tehas-build
top=tehas-v9.9.9-linux-x86_64
mkdir -p "$fake/vendor" "$tb/$top/libexec/adapter/dist"
printf 'the adapter program\n' >"$tb/$top/libexec/tehas-adapter"
printf 'the adapter component\n' >"$tb/$top/libexec/adapter/adapter.wasm"
printf '{"routes":[]}\n' >"$tb/$top/libexec/adapter/dist/routes.json"
printf '{"operations":[]}\n' >"$tb/$top/libexec/adapter/dist/operations.json"
make_tehas() { # rebuild the tarball and its pin from the build folder
  tar -czf "$tmp/$top.tar.gz" -C "$tb" "$top"
  {
    printf 'tag v9.9.9\n'
    printf 'release %s %s.tar.gz\n' "$(sha "$tmp/$top.tar.gz")" "$top"
    for f in tehas-adapter adapter/adapter.wasm adapter/dist/routes.json adapter/dist/operations.json; do
      printf 'file %s libexec/%s\n' "$(sha "$tb/$top/libexec/$f")" "$f"
    done
    printf 'shapes %s\n' 0321f52483b4897154b85cbbddfa3149899bb1853502fc3d50c7df8db379a223
  } >"$fake/vendor/tehas-adapter.pin"
}
pack_adapter() {
  "$fake/scripts/pack-release.sh" v9.9.9-alpha.1 "$1" x86_64 \
    "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/$top.tar.gz" >/dev/null
}
make_tehas
pack_adapter "$tmp/adist"
tar -tzf "$tmp/adist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" >"$tmp/alist"
for want in industry-adapter-files adapter/tehas-adapter adapter/adapter/adapter.wasm \
  adapter/adapter/dist/routes.json adapter/adapter/dist/operations.json; do
  grep -qx "$want" "$tmp/alist" || fail "the pack has no $want"
done
mkdir -p "$tmp/ax"
tar -xzf "$tmp/adist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/ax"
# The tar is one member of the package and uncompressed, holding exactly
# the pinned members, each its pin's hash.
[ -f "$tmp/ax/industry-adapter-files" ] || fail "the package has no industry-adapter-files"
tar -tf "$tmp/ax/industry-adapter-files" | LC_ALL=C sort >"$tmp/afull"
printf '%s\n' adapter/adapter.wasm adapter/dist/operations.json adapter/dist/routes.json tehas-adapter \
  >"$tmp/awant"
cmp -s "$tmp/afull" "$tmp/awant" ||
  fail "the adapter tar holds $(tr '\n' ' ' <"$tmp/afull"), not the pinned members"
mkdir -p "$tmp/at"
tar -xf "$tmp/ax/industry-adapter-files" -C "$tmp/at"
for f in tehas-adapter adapter/adapter.wasm adapter/dist/routes.json adapter/dist/operations.json; do
  [ "$(sha "$tmp/at/$f")" = "$(sha "$tb/$top/libexec/$f")" ] ||
    fail "the adapter tar's $f is not the pinned bytes"
  cmp -s "$tmp/at/$f" "$tmp/ax/adapter/$f" ||
    fail "the package's adapter folder has no $f as the tar holds it"
done
# A member whose bytes are not the pin's stops the pack, even when the
# tarball itself is the pinned one.
printf 'tampered\n' >"$tb/$top/libexec/adapter/dist/routes.json"
tar -czf "$tmp/$top.tar.gz" -C "$tb" "$top"
{
  printf 'tag v9.9.9\n'
  printf 'release %s %s.tar.gz\n' "$(sha "$tmp/$top.tar.gz")" "$top"
  printf 'file %s libexec/tehas-adapter\n' "$(sha "$tb/$top/libexec/tehas-adapter")"
  printf 'file %s libexec/adapter/adapter.wasm\n' "$(sha "$tb/$top/libexec/adapter/adapter.wasm")"
  printf 'file %s libexec/adapter/dist/routes.json\n' \
    1111111111111111111111111111111111111111111111111111111111111111
  printf 'file %s libexec/adapter/dist/operations.json\n' "$(sha "$tb/$top/libexec/adapter/dist/operations.json")"
  printf 'shapes %s\n' 0321f52483b4897154b85cbbddfa3149899bb1853502fc3d50c7df8db379a223
} >"$fake/vendor/tehas-adapter.pin"
st=0
pack_adapter "$tmp/bad" 2>/dev/null || st=$?
[ "$st" = 1 ] || fail "a member that is not the pin's was packed: $st"
[ ! -e "$tmp/bad/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" ] ||
  fail "a member that is not the pin's left a pack"
# The right bytes again, and an aarch64 pack asked for none of it.
printf '{"routes":[]}\n' >"$tb/$top/libexec/adapter/dist/routes.json"
make_tehas
"$fake/scripts/pack-release.sh" v9.9.9-alpha.1 "$tmp/nodist" aarch64 \
  "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" - >/dev/null
tar -tzf "$tmp/nodist/industry-v9.9.9-alpha.1-linux-aarch64.tar.gz" >"$tmp/nolist"
if grep -qE '^(adapter|industry-adapter-files)' "$tmp/nolist"; then
  fail "the pack without a factory tarball carries adapter files"
fi

# The fetch of the factory's tarball the pin names: the release run gives
# the pack only bytes the pin hashes and tehas signs. The laws run on
# fixture bytes with a fixture signature over a folder of this test's own:
# the good signature passes and names the file to the pack, a trusted
# comment naming another file fails, a hash that is not the pin's fails,
# and a pin that names no release is refused.
command -v minisign >/dev/null ||
  fail "minisign is not on PATH: the release workflow installs it before this step"
fx=$root/scripts/fixtures
fbase=$tmp/fetch/base
mkdir -p "$fbase/v9.9.9"
cp "$fx/factory-tarball" "$fbase/v9.9.9/factory-tarball"
cp "$fx/factory-tarball.good.minisig" "$fbase/v9.9.9/factory-tarball.minisig"
hash=$(sha "$fx/factory-tarball")
run_fetch() { # the fetch of the pin in hand, into the folder it names
  GITHUB_ENV=$tmp/fetch/env "$root/scripts/fetch-factory-tarball.sh" \
    "$tmp/fetch/pin" "$fx/fetch-test-key.pub" "$1" "file://$fbase"
}
printf 'tag v9.9.9\nrelease %s factory-tarball\n' "$hash" >"$tmp/fetch/pin"
: >"$tmp/fetch/env"
run_fetch "$tmp/fetch/out" || fail "a factory tarball the pin names was refused"
grep -qx "TEHAS_TARBALL=$tmp/fetch/out/factory-tarball" "$tmp/fetch/env" ||
  fail "the fetch did not name the tarball to the pack"
cmp -s "$fx/factory-tarball" "$tmp/fetch/out/factory-tarball" ||
  fail "the fetched bytes are not the pinned ones"
cp "$fx/factory-tarball.wrong-comment.minisig" "$fbase/v9.9.9/factory-tarball.minisig"
if run_fetch "$tmp/fetch/bad" 2>/dev/null; then
  fail "a signature whose trusted comment names another file was accepted"
fi
cp "$fx/factory-tarball.good.minisig" "$fbase/v9.9.9/factory-tarball.minisig"
printf 'tag v9.9.9\nrelease %s factory-tarball\n' \
  1111111111111111111111111111111111111111111111111111111111111111 >"$tmp/fetch/pin"
if run_fetch "$tmp/fetch/bad" 2>/dev/null; then
  fail "bytes whose hash is not the pin's were accepted"
fi
printf 'tag v9.9.9\nfile %s libexec/tehas-adapter\n' "$hash" >"$tmp/fetch/pin"
if run_fetch "$tmp/fetch/bad" 2>/dev/null; then
  fail "a pin that names no release was fetched from"
fi

echo "pack-release: ok"
