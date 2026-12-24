#!/usr/bin/env bash
# The release's own checks, run by the release workflow before it signs:
# the install script carries the release key and takes its own release
# alone, a pack holds the programs, the workshop's skills and no other,
# in both the flat package and the one of the repository's name with its
# single top folder, the two packages hold what they must and their
# hashes hold, the pair check refuses a pair the pack would never write,
# and whatever the tree pins holds the newest published patch of the line
# before it. The last one reads the pinned repositories' tags, so this
# script needs the network.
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
for p in a b c d e f i; do printf '%s\n' "$p" >"$tmp/$p"; done
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/dist" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" - >/dev/null
tarball=$tmp/dist/industry-v0.0.1-linux-x86_64.tar.gz
newtarball=$tmp/dist/tehas-industry-v0.0.1-linux-x86_64.tar.gz
(cd "$tmp/dist" && sha256sum -c industry-v0.0.1-linux-x86_64.tar.gz.sha256 >/dev/null)
(cd "$tmp/dist" && sha256sum -c tehas-industry-v0.0.1-linux-x86_64.tar.gz.sha256 >/dev/null)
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
  [ "$(cat "$tmp/x/industry-millwright")" = e ] && [ "$(cat "$tmp/x/industry-fleet")" = f ] &&
  [ "$(cat "$tmp/x/industry-interface")" = i ] ||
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

# The new package of the repository's name: one top folder of it, the
# programs in bin/ with the gone rows left out, VERSION, COMMIT and
# LICENSE at its top, and the skills. Nothing flat beside them.
top=tehas-industry-v0.0.1
tar -tzf "$newtarball" | LC_ALL=C sort >"$tmp/nlist"
{
  printf '%s/\n%s/bin/\n' "$top" "$top"
  printf '%s\n' "$top/VERSION" "$top/COMMIT" "$top/LICENSE"
  grep -v '^#' "$root/crates/industry/src/release-programs" | while read -r p goes; do
    [ -z "$p" ] || [ "$goes" = gone ] || echo "$top/bin/$p"
  done
  grep '^skills/' "$tmp/list" | sed "s#^#$top/#"
} | LC_ALL=C sort >"$tmp/nwant"
cmp -s "$tmp/nlist" "$tmp/nwant" ||
  fail "the new package is not the top folder with bin/, the three files and the skills: $(diff "$tmp/nwant" "$tmp/nlist" | tr '\n' ' ')"
mkdir -p "$tmp/nx"
tar -xzf "$newtarball" -C "$tmp/nx"
[ "$(cat "$tmp/nx/$top/VERSION")" = v0.0.1 ] || fail "VERSION does not name the tag"
[ "$(cat "$tmp/nx/$top/COMMIT")" = "$(git -C "$root" rev-parse HEAD)" ] ||
  fail "COMMIT does not name the commit the pack came from"
cmp -s "$tmp/nx/$top/LICENSE" "$root/LICENSE" || fail "LICENSE is not the repository's"
[ "$(cat "$tmp/nx/$top/bin/industry")" = a ] && [ "$(cat "$tmp/nx/$top/bin/industry-fleet")" = f ] &&
  [ "$(cat "$tmp/nx/$top/bin/industry-interface")" = i ] ||
  fail "the programs are not in bin/ of the new package where they were given"
if [ -e "$tmp/nx/$top/bin/industry-wizard" ]; then
  fail "the new package carries the stub of a program that is gone"
fi
if grep -qxF industry-adapter-files "$tmp/nlist" || grep -q "^$top/adapter/" "$tmp/nlist"; then
  fail "the new package carries the adapter tar or folder, which belong to the other shape"
fi

# The pack's own byte check and strict walk, asked directly, so a pair it
# would never write is refused: the good pair passes, a member that
# differs between the two packages is refused, a member of the new
# package outside the top folder is refused, a member only one package
# holds is refused, and a path the walk refuses stops the pair.
check() { # <top> <old> <new> [pin]
  "$root/scripts/pack-release.sh" --check "$@" 2>"$tmp/check-err"
}
check "$top" "$tarball" "$newtarball" ||
  fail "the pair the pack wrote was refused: $(tr '\n' ' ' <"$tmp/check-err")"
repack() { # <out> <dir> [member...]: the same flags the pack uses
  local out=$1 dir=$2
  shift 2
  [ $# -gt 0 ] || set -- $(cd "$dir" && ls)
  tar --owner=0 --group=0 --numeric-owner --mode='u+rwX,go+rX,go-w' --sort=name \
    -czf "$out" -C "$dir" "$@"
}
# One byte changed in place, so the pair differs in bytes and in nothing
# else: the byte check must be what refuses it.
tamper_byte() { # <file>
  printf 'T' | dd of="$1" bs=1 count=1 seek=0 conv=notrunc status=none
}
odir=$tmp/od ndir=$tmp/nd
mkdir -p "$odir" "$ndir"
tar -xzf "$tarball" -C "$odir"
tar -xzf "$newtarball" -C "$ndir"
# A member whose bytes differ between the packages is refused, whichever
# side holds them.
for side in o n; do
  rm -rf "$tmp/tamper-o" "$tmp/tamper-n"
  cp -R "$odir" "$tmp/tamper-o"
  cp -R "$ndir" "$tmp/tamper-n"
  if [ "$side" = o ]; then
    tamper_byte "$tmp/tamper-o/skills/$(head -1 "$tmp/want")/SKILL.md"
  else
    tamper_byte "$(find "$tmp/tamper-n/$top/skills" -name SKILL.md | head -1)"
  fi
  repack "$tmp/tampered-old.tar.gz" "$tmp/tamper-o"
  repack "$tmp/tampered-new.tar.gz" "$tmp/tamper-n" "$top"
  if check "$top" "$tmp/tampered-old.tar.gz" "$tmp/tampered-new.tar.gz"; then
    fail "a member that differs between the two packages on the $side side was accepted"
  fi
  grep -q 'differs between the two packages' "$tmp/check-err" ||
    fail "the pair check refused for another reason on the $side side: $(tr '\n' ' ' <"$tmp/check-err")"
done
# A member stored with another mode than its twin is refused by the
# listing of kinds and modes, before any byte is read. The repack here
# keeps the modes of the tree, since the pack's own flag would set them
# equal again.
rm -rf "$tmp/tamper-m"
cp -R "$odir" "$tmp/tamper-m"
chmod 700 "$tmp/tamper-m/industry-gateway"
( cd "$tmp/tamper-m" && tar --owner=0 --group=0 --numeric-owner --sort=name \
  -czf "$tmp/moded-old.tar.gz" $(ls) )
if check "$top" "$tmp/moded-old.tar.gz" "$newtarball"; then
  fail "a member stored with another mode than its twin was accepted"
fi
grep -q 'kinds and modes' "$tmp/check-err" ||
  fail "the other mode was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
# A member of the new package outside the top folder is refused by the
# strict walk.
printf 'stray\n' >"$ndir/stray"
repack "$tmp/stray-new.tar.gz" "$ndir" "$top" stray
if check "$top" "$tarball" "$tmp/stray-new.tar.gz"; then
  fail "a member of the new package outside the top folder was accepted"
fi
grep -q 'lives under the one top folder' "$tmp/check-err" ||
  fail "the strict walk refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
# A member only the new package holds, beyond VERSION, COMMIT and LICENSE
# and the adapter folder, is refused.
printf 'extra\n' >"$ndir/$top/EXTRA"
repack "$tmp/extra-new.tar.gz" "$ndir" "$top"
if check "$top" "$tarball" "$tmp/extra-new.tar.gz"; then
  fail "a member only the new package holds was accepted"
fi
rm -f "$ndir/$top/EXTRA"
# A path longer than the 100 bytes the walk reads is refused.
deep=$top/skills/deep
while [ "${#deep}" -le 100 ]; do deep=$deep/deeper; done
mkdir -p "$ndir/$deep"
printf 'deep\n' >"$ndir/$deep/SKILL.md"
repack "$tmp/deep-new.tar.gz" "$ndir" "$top"
if check "$top" "$tarball" "$tmp/deep-new.tar.gz"; then
  fail "a path the strict walk refuses was packed"
fi
grep -q '100 bytes' "$tmp/check-err" ||
  fail "the long path was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
rm -rf "$ndir/$top/skills/deep"
# The archive lister's own status: both member-listing loops of the pair
# check read a listing the pack weighed, and a listing read through a
# process substitution hides the lister's death from errexit and
# pipefail. A corrupt package that makes the lister die must stop the
# check by name, not read as zero members the walks and the comparison
# pass on.
printf 'this is no gzip stream at all\n' >"$tmp/corrupt.tar.gz"
if check "$top" "$tmp/corrupt.tar.gz" "$newtarball"; then
  fail "a corrupt old package passed the pair check with zero members"
fi
grep -q 'the archive lister failed' "$tmp/check-err" ||
  fail "the corrupt old package was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
if check "$top" "$tarball" "$tmp/corrupt.tar.gz"; then
  fail "a corrupt new package passed the pair check with zero members"
fi
grep -q 'the archive lister failed' "$tmp/check-err" ||
  fail "the corrupt new package was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"

for tag in v0.0.1-alpha.1 v0.0.1-beta.1 v0.0.1-rc.12; do
  "$root/scripts/pack-release.sh" "$tag" "$tmp/pre" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" - >/dev/null ||
    fail "the pre-release $tag was not packed"
  [ -f "$tmp/pre/industry-$tag-linux-x86_64.tar.gz" ] || fail "the pre-release $tag is not named by its tag"
  [ -f "$tmp/pre/tehas-industry-$tag-linux-x86_64.tar.gz" ] ||
    fail "the pre-release $tag has no package of the repository's name"
done
for tag in v0.0.1-alpha v0.0.1-beta v0.0.1-beta1 v0.0.1-alpha.01 v0.0.1-rc.01 v0.0.1-dev.1 v0.0.1+build v0.0.1-rc.1.1; do
  if "$root/scripts/pack-release.sh" "$tag" "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" - 2>/dev/null; then
    fail "the tag $tag was packed"
  fi
done
if "$root/scripts/pack-release.sh" 0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" - 2>/dev/null; then
  fail "a tag without v was packed"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" i686 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" - 2>/dev/null; then
  fail "an architecture other than x86_64 and aarch64 was packed"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" 2>/dev/null; then
  fail "a pack without the workshop's programs was made"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" - 2>/dev/null; then
  fail "a pack without industry-interface was made"
fi
# Seven programs are given and no more, then the factory's tarball or "-":
# 1.x's industry-concierge and industry-patrol are not packed, and 2.0's
# industry-wizard is the stub.
printf 'g\n' >"$tmp/g"
st=0
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/seven" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" "$tmp/g" "$tmp/g" "$tmp/g" 2>/dev/null || st=$?
[ "$st" = 64 ] || fail "a thirteenth argument was not refused with 64: $st"
[ ! -e "$tmp/seven" ] || fail "a thirteenth argument left a pack"
# A file that is not the pinned factory tarball stops the pack.
st=0
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/seven" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" "$tmp/g" 2>/dev/null || st=$?
[ "$st" = 1 ] || fail "a file that is not the pinned tarball was not refused with 1: $st"
# No step of the gate is a condition of a pack any more: the page models'
# property tests are the Interface's (tehas-app/tehas-interface#22). One
# fake tree whose gate holds no property step packs every kind of tag, and
# the adapter's laws below pack in it too.
fake=$tmp/fake
mkdir -p "$fake/scripts" "$fake/crates/industry/src" "$fake/skills/one" "$fake/deploy"
cp -R "$root/deploy/gone" "$fake/deploy/gone"
cp "$root/LICENSE" "$fake/LICENSE"
cp "$root/scripts/pack-release.sh" "$fake/scripts/pack-release.sh"
printf 'industry host\nindustry-gateway host\nindustry-workshop host\nindustry-mcp host\nindustry-millwright host\nindustry-interface host\nindustry-fleet laptop\nindustry-wizard gone\n' \
  >"$fake/crates/industry/src/release-programs"
printf 'one\n' >"$fake/crates/industry/src/workshop-skills"
printf 'one skill\n' >"$fake/skills/one/SKILL.md"
printf 'a gate with no property step\n' >"$fake/scripts/verify.sh"
git -C "$fake" init -q
git -C "$fake" -c user.email=t@example.com -c user.name=Test commit -qm empty --allow-empty
for tag in v9.9.9-alpha.1 v9.9.9-beta.2 v9.9.9-rc.1 v9.9.9; do
  "$fake/scripts/pack-release.sh" "$tag" "$tmp/fake-dist-$tag" x86_64 \
    "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" - >/dev/null ||
    fail "$tag was refused with no property step in the gate"
done
# The adapter host's files: the pack takes them from the factory's tarball
# the pin names, compares every member with the pin, and carries them as
# the one uncompressed tar of the old package and as the adapter folder of
# the new one.
sha() { sha256sum "$1" | cut -d' ' -f1; }
tb=$tmp/tehas-build
# The factory's real shape, read from the published packages themselves:
# the file carries the architecture ending, its one top folder does not.
# A pack that names the folder after the file reaches for a folder the
# release never carries, which is the failure this law keeps dead.
tbtop=tehas-v9.9.9
tbfile=tehas-v9.9.9-linux-x86_64
mkdir -p "$fake/vendor" "$tb/$tbtop/libexec/adapter/dist"
printf 'the adapter program\n' >"$tb/$tbtop/libexec/tehas-adapter"
printf 'the adapter component\n' >"$tb/$tbtop/libexec/adapter/adapter.wasm"
printf '{"routes":[]}\n' >"$tb/$tbtop/libexec/adapter/dist/routes.json"
printf '{"operations":[]}\n' >"$tb/$tbtop/libexec/adapter/dist/operations.json"
# A program of the factory alone, standing in the same libexec beside the
# pinned members: the pack must not carry it into the adapter folder.
printf 'a program of the factory alone\n' >"$tb/$tbtop/libexec/tehas-analytics"
make_tehas() { # rebuild the tarball and its pin from the build folder
  tar -czf "$tmp/$tbfile.tar.gz" -C "$tb" "$tbtop"
  {
    printf 'tag v9.9.9\n'
    printf 'release %s %s.tar.gz\n' "$(sha "$tmp/$tbfile.tar.gz")" "$tbfile"
    for f in tehas-adapter adapter/adapter.wasm adapter/dist/routes.json adapter/dist/operations.json; do
      printf 'file %s libexec/%s\n' "$(sha "$tb/$tbtop/libexec/$f")" "$f"
    done
    printf 'shapes %s\n' 0321f52483b4897154b85cbbddfa3149899bb1853502fc3d50c7df8db379a223
  } >"$fake/vendor/tehas-adapter.pin"
}
pack_adapter() {
  "$fake/scripts/pack-release.sh" v9.9.9-alpha.1 "$1" x86_64 \
    "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" "$tmp/$tbfile.tar.gz" >/dev/null
}
make_tehas
pack_adapter "$tmp/adist"
tar -tzf "$tmp/adist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" >"$tmp/alist"
tar -tzf "$tmp/adist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" >"$tmp/anlist"
grep -qxF industry-adapter-files "$tmp/alist" ||
  fail "the old package holds no industry-adapter-files, which 2.1 installs"
if grep -q '^adapter/' "$tmp/alist"; then
  fail "the old package carries the adapter folder, which belongs to the new shape"
fi
if grep -qxF industry-adapter-files "$tmp/anlist"; then
  fail "the new package carries the one tar, which belongs to the old shape"
fi
atop=tehas-industry-v9.9.9-alpha.1
for want in adapter/tehas-adapter adapter/adapter/adapter.wasm \
  adapter/adapter/dist/routes.json adapter/adapter/dist/operations.json; do
  grep -qx "$atop/$want" "$tmp/anlist" || fail "the new package has no $want"
done
# The same folder carries the pinned members and no other file of the
# factory's libexec, which holds programs of its own beside them.
if grep -qxF "$atop/adapter/tehas-analytics" "$tmp/anlist"; then
  fail "the new package's adapter folder carries tehas-analytics, which the pin does not name"
fi
mkdir -p "$tmp/ax" "$tmp/anx"
tar -xzf "$tmp/adist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/ax"
tar -xzf "$tmp/adist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/anx"
# The tar is one member of the old package and uncompressed, holding
# exactly the pinned members, each its pin's hash, and the new package's
# adapter folder holds the same members at the same paths.
[ -f "$tmp/ax/industry-adapter-files" ] || fail "the old package has no industry-adapter-files"
tar -tf "$tmp/ax/industry-adapter-files" | LC_ALL=C sort >"$tmp/afull"
printf '%s\n' adapter/adapter.wasm adapter/dist/operations.json adapter/dist/routes.json tehas-adapter \
  >"$tmp/awant"
cmp -s "$tmp/afull" "$tmp/awant" ||
  fail "the adapter tar holds $(tr '\n' ' ' <"$tmp/afull"), not the pinned members"
mkdir -p "$tmp/at"
tar -xf "$tmp/ax/industry-adapter-files" -C "$tmp/at"
for f in tehas-adapter adapter/adapter.wasm adapter/dist/routes.json adapter/dist/operations.json; do
  [ "$(sha "$tmp/at/$f")" = "$(sha "$tb/$tbtop/libexec/$f")" ] ||
    fail "the adapter tar's $f is not the pinned bytes"
  cmp -s "$tmp/at/$f" "$tmp/anx/$atop/adapter/$f" ||
    fail "the new package's adapter folder has no $f as the tar holds it"
done
# The good adapter pair passes the pair check with its pin.
check "$atop" "$tmp/adist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" \
  "$tmp/adist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" "$fake/vendor/tehas-adapter.pin" ||
  fail "the adapter pair the pack wrote was refused: $(tr '\n' ' ' <"$tmp/check-err")"
# The tar and the adapter folder may not drift apart.
rm -rf "$tmp/adrift"
mkdir -p "$tmp/adrift"
tar -xzf "$tmp/adist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/adrift"
printf 'torn\n' >"$tmp/adrift/$atop/adapter/tehas-adapter"
repack "$tmp/adrift-new.tar.gz" "$tmp/adrift" "$atop"
if check "$atop" "$tmp/adist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" \
  "$tmp/adrift-new.tar.gz" "$fake/vendor/tehas-adapter.pin"; then
  fail "an adapter folder that differs from the tar was accepted"
fi
grep -q "differs between the old package's tar" "$tmp/check-err" ||
  fail "the adapter drift was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
# A member whose bytes are not the pin's stops the pack, even when the
# tarball itself is the pinned one.
printf 'tampered\n' >"$tb/$tbtop/libexec/adapter/dist/routes.json"
tar -czf "$tmp/$tbfile.tar.gz" -C "$tb" "$tbtop"
{
  printf 'tag v9.9.9\n'
  printf 'release %s %s.tar.gz\n' "$(sha "$tmp/$tbfile.tar.gz")" "$tbfile"
  printf 'file %s libexec/tehas-adapter\n' "$(sha "$tb/$tbtop/libexec/tehas-adapter")"
  printf 'file %s libexec/adapter/adapter.wasm\n' "$(sha "$tb/$tbtop/libexec/adapter/adapter.wasm")"
  printf 'file %s libexec/adapter/dist/routes.json\n' \
    1111111111111111111111111111111111111111111111111111111111111111
  printf 'file %s libexec/adapter/dist/operations.json\n' "$(sha "$tb/$tbtop/libexec/adapter/dist/operations.json")"
  printf 'shapes %s\n' 0321f52483b4897154b85cbbddfa3149899bb1853502fc3d50c7df8db379a223
} >"$fake/vendor/tehas-adapter.pin"
st=0
pack_adapter "$tmp/bad" 2>/dev/null || st=$?
[ "$st" = 1 ] || fail "a member that is not the pin's was packed: $st"
[ ! -e "$tmp/bad/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" ] ||
  fail "a member that is not the pin's left a pack"
[ ! -e "$tmp/bad/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" ] ||
  fail "a member that is not the pin's left the new pack too"
# The right bytes again, and an aarch64 pack asked for none of it.
printf '{"routes":[]}\n' >"$tb/$tbtop/libexec/adapter/dist/routes.json"
make_tehas
"$fake/scripts/pack-release.sh" v9.9.9-alpha.1 "$tmp/nodist" aarch64 \
  "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" - >/dev/null
tar -tzf "$tmp/nodist/industry-v9.9.9-alpha.1-linux-aarch64.tar.gz" >"$tmp/nolist"
tar -tzf "$tmp/nodist/tehas-industry-v9.9.9-alpha.1-linux-aarch64.tar.gz" >"$tmp/nonlist"
if grep -qE '^(adapter|industry-adapter-files)' "$tmp/nolist" ||
  grep -qE "^($atop/adapter/|industry-adapter-files)" "$tmp/nonlist"; then
  fail "the pack without a factory tarball carries adapter files"
fi
check "$atop" "$tmp/nodist/industry-v9.9.9-alpha.1-linux-aarch64.tar.gz" \
  "$tmp/nodist/tehas-industry-v9.9.9-alpha.1-linux-aarch64.tar.gz" ||
  fail "the pair without adapter files was refused: $(tr '\n' ' ' <"$tmp/check-err")"
# A pinned factory package with no single top folder is refused: a file
# written beside the one folder stops the pack before any member is read,
# and no package is written.
printf 'stray\n' >"$tb/STRAY"
tar -czf "$tmp/$tbfile.tar.gz" -C "$tb" "$tbtop" STRAY
sed -i "s#^release [^ ]* #release $(sha "$tmp/$tbfile.tar.gz") #" \
  "$fake/vendor/tehas-adapter.pin"
st=0
pack_adapter "$tmp/stray" 2>"$tmp/stray-err" || st=$?
[ "$st" = 1 ] || fail "a pinned factory package with no single top folder was packed: $st"
grep -q 'holds no one top folder' "$tmp/stray-err" ||
  fail "the stray entry was refused for another reason: $(tr '\n' ' ' <"$tmp/stray-err")"
[ ! -e "$tmp/stray/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" ] ||
  fail "a package with no single top folder left a pack"
[ ! -e "$tmp/stray/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" ] ||
  fail "a package with no single top folder left the new pack too"
rm -f "$tb/STRAY"
make_tehas

# The front of the pinned tehas release (tehas-app/tehas-industry#3101):
# the pack weighs the member libexec/front/tehas-front of the factory's
# tarball against vendor/tehas-front.pin and carries it in the package of
# the repository's name, so the release holds the front its pin names.
mkdir -p "$tb/$tbtop/libexec/front"
printf '#!/bin/sh\necho front\n' >"$tb/$tbtop/libexec/front/tehas-front"
make_tehas
fhash=$(sha "$tb/$tbtop/libexec/front/tehas-front")
front_pin() { # <out> [tag]
  {
    printf 'tag %s\n' "${2:-v9.9.9}"
    printf 'file %s libexec/front/tehas-front\n' "$fhash"
  } >"$1"
}
front_pin "$fake/vendor/tehas-front.pin"
pack_front() { # <dist> [front-file]
  "$fake/scripts/pack-release.sh" v9.9.9-alpha.1 "$1" x86_64 \
    "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/i" \
    "$tmp/$tbfile.tar.gz" "${2:-$tmp/$tbfile.tar.gz}" >/dev/null
}
pack_front "$tmp/fdist"
atop=tehas-industry-v9.9.9-alpha.1
tar -tzf "$tmp/fdist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" >"$tmp/flist"
grep -qxF "$atop/libexec/front/tehas-front" "$tmp/flist" ||
  fail "the new package carries no libexec/front/tehas-front"
if tar -tzf "$tmp/fdist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" | grep -q '^libexec/'; then
  fail "the flat package carries the front, which stands in the new shape alone"
fi
rm -rf "$tmp/fx"
mkdir -p "$tmp/fx"
tar -xzf "$tmp/fdist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/fx"
cmp -s "$tmp/fx/$atop/libexec/front/tehas-front" "$tb/$tbtop/libexec/front/tehas-front" ||
  fail "the carried front is not the bytes of the pinned tarball"
[ "$(stat -c %a "$tmp/fx/$atop/libexec/front/tehas-front")" = 755 ] ||
  fail "the carried front does not stand executable"
# The pair with the front passes the pair check: the front is a member
# the flat shape never carries.
check "$atop" "$tmp/fdist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" \
  "$tmp/fdist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" "$fake/vendor/tehas-adapter.pin" ||
  fail "the pair with the front was refused: $(tr '\n' ' ' <"$tmp/check-err")"
# A front that is not the pin's stops the pack, and leaves no package.
printf 'tampered\n' >"$tb/$tbtop/libexec/front/tehas-front"
tar -czf "$tmp/$tbfile.tar.gz" -C "$tb" "$tbtop"
sed -i "s#^release [^ ]* #release $(sha "$tmp/$tbfile.tar.gz") #" \
  "$fake/vendor/tehas-adapter.pin"
st=0
pack_front "$tmp/fbad" 2>"$tmp/fbad-err" || st=$?
[ "$st" = 1 ] || fail "a front that is not the pin's was packed: $st"
grep -q 'libexec/front/tehas-front is' "$tmp/fbad-err" ||
  fail "the wrong front was refused for another reason: $(tr '\n' ' ' <"$tmp/fbad-err")"
[ ! -e "$tmp/fbad/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" ] ||
  fail "a wrong front left a pack"
printf '#!/bin/sh\necho front\n' >"$tb/$tbtop/libexec/front/tehas-front"
# A front from another tag's package is refused before any byte is read.
st=0
pack_front "$tmp/ftag" tehas-v9.9.8-linux-x86_64.tar.gz 2>"$tmp/ftag-err" || st=$?
[ "$st" = 1 ] || fail "a front file of another tag was packed: $st"
grep -q 'is not the pinned front tarball tehas-v9.9.9-linux-x86_64.tar.gz' "$tmp/ftag-err" ||
  fail "the other front file was refused for another reason: $(tr '\n' ' ' <"$tmp/ftag-err")"
# A package with no front inside it is refused by name.
mv "$tb/$tbtop/libexec/front" "$tmp/front-away"
tar -czf "$tmp/$tbfile.tar.gz" -C "$tb" "$tbtop"
sed -i "s#^release [^ ]* #release $(sha "$tmp/$tbfile.tar.gz") #" \
  "$fake/vendor/tehas-adapter.pin"
st=0
pack_front "$tmp/fnone-in" 2>"$tmp/fnone-in-err" || st=$?
[ "$st" = 1 ] || fail "a package with no front inside it was packed: $st"
grep -q 'no libexec/front/tehas-front inside it' "$tmp/fnone-in-err" ||
  fail "the missing front was refused for another reason: $(tr '\n' ' ' <"$tmp/fnone-in-err")"
mv "$tmp/front-away" "$tb/$tbtop/libexec/front"
# A front pin with no file line, or no tag, stops the pack by name.
printf 'tag v9.9.9\n' >"$fake/vendor/tehas-front.pin"
st=0
pack_front "$tmp/fnoline" 2>"$tmp/fnoline-err" || st=$?
[ "$st" = 1 ] || fail "a front pin with no file line was packed: $st"
grep -q 'names no file line for libexec/front/tehas-front' "$tmp/fnoline-err" ||
  fail "the pinless front was refused for another reason: $(tr '\n' ' ' <"$tmp/fnoline-err")"
printf 'file %s libexec/front/tehas-front\n' "$fhash" >"$fake/vendor/tehas-front.pin"
st=0
pack_front "$tmp/fnotag" 2>"$tmp/fnotag-err" || st=$?
[ "$st" = 1 ] || fail "a front pin with no tag was packed: $st"
grep -q 'names no tag' "$tmp/fnotag-err" ||
  fail "the tagless front was refused for another reason: $(tr '\n' ' ' <"$tmp/fnotag-err")"
# The front's bytes again, the pin again, and a pack given none of it.
make_tehas
front_pin "$fake/vendor/tehas-front.pin"
pack_front "$tmp/fnone" -
if tar -tzf "$tmp/fnone/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" |
  grep -q "^$atop/libexec"; then
  fail "the pack without a front tarball carries libexec"
fi

# The install script takes its own release alone. The copy in the tree
# carries no tag written in, so it stops and installs nothing; a published
# copy installs its own tag with or without --version, and --version with
# another tag is refused with that tag's own install named. It never reads
# latest: what it installs is the release it was published with.
if grep -q 'latest' "$root/deploy/install"; then
  fail "deploy/install reads latest, which is not its own release"
fi
st=0
out=$(sh "$root/deploy/install" 2>&1) || st=$?
[ "$st" = 1 ] || fail "the install script in the tree installed something with no tag written in: $st"
printf '%s\n' "$out" | grep -q 'installs nothing' ||
  fail "the install script in the tree does not say it installs nothing: $out"
if sh "$root/deploy/install" --version v9.9.9 2>/dev/null; then
  fail "the install script in the tree took --version although it carries no tag"
fi
sed 's/^TAG=$/TAG=v9.9.9/' "$root/deploy/install" >"$tmp/install-tagged"
st=0
out=$(sh "$tmp/install-tagged" --version v9.9.8 2>&1) || st=$?
[ "$st" = 64 ] || fail "--version with another tag was not refused with 64: $st"
printf '%s\n' "$out" | grep -q 'v9\.9\.8/install' ||
  fail "--version with another tag did not name that tag's own install: $out"
# Past the rules of its own release the script asks for root, so on a
# builder it stops at 77: the tag rules let its own release through and
# nothing beyond it.
st=0
sh "$tmp/install-tagged" >/dev/null 2>&1 || st=$?
[ "$st" = 77 ] || fail "the tagged install script did not reach the root check for its own release: $st"
st=0
sh "$tmp/install-tagged" --version v9.9.9 >/dev/null 2>&1 || st=$?
[ "$st" = 77 ] || fail "the tagged install script did not reach the root check for its own tag: $st"
# The adapter swap moves the previous version aside whole into a kept
# copy with the process number in its name, so an install killed between
# the moves leaves a copy the next run does not know by name. The sweep
# block of deploy/install removes those stale copies at install start,
# before the swap begins, and touches nothing else. It stands between
# its markers and runs as a block of its own, the way the adapter swap
# does in crates/provision/tests/it/release.rs.
st=0
grep -q '# kept-sweep begin' "$root/deploy/install" || st=$?
[ "$st" = 0 ] || fail "deploy/install holds no kept sweep"
st=0
grep -qF 'mv "$ADAPTER/$version" "$kept"' "$root/deploy/install" || st=$?
[ "$st" = 0 ] || fail "deploy/install holds no kept swap for the sweep to precede"
sweep_at=$(grep -n '# kept-sweep begin' "$root/deploy/install" | head -1 | cut -d: -f1) || true
swap_at=$(grep -nF 'mv "$ADAPTER/$version" "$kept"' "$root/deploy/install" | head -1 | cut -d: -f1) || true
[ -n "$sweep_at" ] && [ -n "$swap_at" ] || fail "the kept sweep or the kept swap cannot be found"
[ "$sweep_at" -lt "$swap_at" ] || fail "the kept sweep does not stand before the swap begins"
sweep=$(sed -n '/# kept-sweep begin/,/# kept-sweep end/p' "$root/deploy/install")
printf '%s\n' "$sweep" | grep -qF '"$ADAPTER"/.kept-' ||
  fail "the sweep is no sweep of kept copies under the adapter home"
printf '%s\n' "$sweep" >"$tmp/sweep.sh"
ahome=$tmp/adapter-home
rm -rf "$ahome"
mkdir -p "$ahome/.kept-v9.9.9.4242" "$ahome/v9.9.9" "$ahome/.new-v9.9.9.4242" "$ahome/.keep-me"
printf 'kept\n' >"$ahome/.kept-v9.9.9.4242/tehas-adapter"
ADAPTER="$ahome" sh "$tmp/sweep.sh" || fail "the kept sweep refused a run"
[ ! -e "$ahome/.kept-v9.9.9.4242" ] || fail "a stale kept copy stayed through the sweep"
[ -d "$ahome/v9.9.9" ] || fail "the sweep took the live version with it"
[ -d "$ahome/.new-v9.9.9.4242" ] || fail "the sweep took a hold name, which is not its to sweep"
[ -d "$ahome/.keep-me" ] || fail "the sweep took something that is no kept copy"
# A home with no stale copy is no reason to refuse: the sweep runs again
# clean, refusing nothing.
ADAPTER="$ahome" sh "$tmp/sweep.sh" || fail "the kept sweep refused a home holding no kept copy"

# The fetch of the factory's tarball the pin names: the release run gives
# the pack only bytes the pin hashes and tehas signs. The laws run on
# fixture bytes with a fixture signature over a folder of this test's own:
# the good signature passes and names the file to the pack, a trusted
# comment naming another file fails, a hash that is not the pin's fails,
# and the front's pin, which names no release, is fetched as the tarball
# of its tag line and named to the pack as FRONT_TARBALL.
command -v minisign >/dev/null ||
  fail "minisign is not on PATH: the release workflow installs it before this step"
fx=$root/scripts/fixtures
fbase=$tmp/fetch/base
mkdir -p "$fbase/v9.9.9"
cp "$fx/factory-tarball" "$fbase/v9.9.9/factory-tarball"
cp "$fx/factory-tarball.good.minisig" "$fbase/v9.9.9/factory-tarball.minisig"
hash=$(sha "$fx/factory-tarball")
run_fetch() { # the fetch of the adapter's pin in hand, into the folder it names
  GITHUB_ENV=$tmp/fetch/env "$root/scripts/fetch-factory-tarball.sh" \
    "$tmp/fetch/pin" "$fx/fetch-test-key.pub" "$1" adapter "file://$fbase"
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
printf 'file %s libexec/front/tehas-front\n' "$hash" >"$tmp/fetch/pin"
if run_fetch "$tmp/fetch/bad" 2>/dev/null; then
  fail "a pin that names no tag was fetched from"
fi
# The front's pin names no release (tehas-app/tehas-industry#3101): the
# tarball is then the one of the tag line, named as the factory names its
# packages. Its hash stands at no pin, so the fetch checks the signature
# alone and the pack weighs the member inside; a fixture key of this run's
# own signs the fixture package.
ftar=tehas-v9.9.9-linux-x86_64.tar.gz
printf 'the factory package with a front inside\n' >"$fbase/v9.9.9/$ftar"
printf '\n\n' | minisign -G -p "$tmp/fetch/front-key.pub" -s "$tmp/fetch/front-key.sec" >/dev/null 2>&1 ||
  fail "minisign refused to make the front fixture's key"
printf '\n' | minisign -S -s "$tmp/fetch/front-key.sec" -m "$fbase/v9.9.9/$ftar" \
  -t "tehas v9.9.9 $ftar" -x "$fbase/v9.9.9/$ftar.minisig" >/dev/null 2>&1 ||
  fail "minisign refused to sign the front fixture"
run_front() { # the fetch of the front's pin, into the folder it names
  GITHUB_ENV=$tmp/fetch/env "$root/scripts/fetch-factory-tarball.sh" \
    "$tmp/fetch/pin" "$tmp/fetch/front-key.pub" "$1" front "file://$fbase"
}
printf 'tag v9.9.9\nfile %s libexec/front/tehas-front\n' "$hash" >"$tmp/fetch/pin"
: >"$tmp/fetch/env"
run_front "$tmp/fetch/fout" || fail "the tarball of a pin without a release line was refused"
grep -qx "FRONT_TARBALL=$tmp/fetch/fout/$ftar" "$tmp/fetch/env" ||
  fail "the fetch did not name the front tarball to the pack"
cmp -s "$fbase/v9.9.9/$ftar" "$tmp/fetch/fout/$ftar" ||
  fail "the fetched front package is not the fixture's bytes"
printf 'torn\n' >>"$fbase/v9.9.9/$ftar"
if run_front "$tmp/fetch/fbad" 2>/dev/null; then
  fail "a front package the signature does not hold was fetched"
fi
printf 'the factory package with a front inside\n' >"$fbase/v9.9.9/$ftar"
st=0
out=$(printf '\n' | minisign -S -s "$tmp/fetch/front-key.sec" -m "$fbase/v9.9.9/$ftar" \
  -t "tehas v9.9.9 tehas-front-v9.9.9-linux-x86_64" -x "$fbase/v9.9.9/$ftar.minisig" 2>&1) || st=$?
[ "$st" = 0 ] || fail "minisign refused to resign the front fixture: $out"
if run_front "$tmp/fetch/fbad" 2>/dev/null; then
  fail "a front package signed as another file was fetched"
fi
# The fetch is told which pin it reads (tehas-app/tehas-industry#3106):
# it never guesses from the shape of the pin. An adapter pin that lost its
# release line is refused by name, not fetched as the front's tarball of
# the tag line; a front pin that carries a release line is refused by name
# too; a kind besides the two is a bad argument.
st=0
printf 'tag v9.9.9\n' >"$tmp/fetch/tehas-adapter.pin"
: >"$tmp/fetch/env"
out=$(GITHUB_ENV=$tmp/fetch/env "$root/scripts/fetch-factory-tarball.sh" \
  "$tmp/fetch/tehas-adapter.pin" "$fx/fetch-test-key.pub" "$tmp/fetch/nofetch" adapter \
  "file://$fbase" 2>&1) || st=$?
[ "$st" = 1 ] || fail "an adapter pin without its release line was fetched: $st"
printf '%s\n' "$out" | grep -qF tehas-adapter.pin ||
  fail "the adapter pin without its release line was refused without naming it: $out"
[ ! -e "$tmp/fetch/nofetch" ] ||
  fail "an adapter pin without its release line fetched bytes of its own"
if grep -q FRONT_TARBALL "$tmp/fetch/env"; then
  fail "the lost adapter pin was named to the pack as the front's tarball"
fi
st=0
printf 'tag v9.9.9\nrelease %s factory-tarball\n' "$hash" >"$tmp/fetch/tehas-front.pin"
out=$(GITHUB_ENV=$tmp/fetch/env "$root/scripts/fetch-factory-tarball.sh" \
  "$tmp/fetch/tehas-front.pin" "$tmp/fetch/front-key.pub" "$tmp/fetch/nofetch-front" front \
  "file://$fbase" 2>&1) || st=$?
[ "$st" = 1 ] || fail "a front pin carrying a release line was fetched: $st"
printf '%s\n' "$out" | grep -qF tehas-front.pin ||
  fail "the front pin with a release line was refused without naming it: $out"
[ ! -e "$tmp/fetch/nofetch-front" ] ||
  fail "a front pin with a release line fetched bytes of its own"
st=0
out=$(GITHUB_ENV=$tmp/fetch/env "$root/scripts/fetch-factory-tarball.sh" \
  "$tmp/fetch/pin" "$fx/fetch-test-key.pub" "$tmp/fetch/nofetch-kind" neither \
  "file://$fbase" 2>&1) || st=$?
[ "$st" = 64 ] || fail "a kind besides adapter and front was not refused with 64: $st"
[ ! -e "$tmp/fetch/nofetch-kind" ] || fail "a bad kind reached for bytes"

# A second file under libexec may not pass the pair check unseen
# (tehas-app/tehas-industry#3106): the comparison of the two packages
# leaves out precisely the files the pins name, the front member of the
# front's pin and the files of the adapter pin, and refuses any other file
# standing under libexec in either package.
rm -rf "$tmp/libplant"
mkdir -p "$tmp/libplant"
tar -xzf "$tmp/fdist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/libplant"
printf 'sneaky\n' >"$tmp/libplant/$atop/libexec/tehas-sneaky"
repack "$tmp/libplant-new.tar.gz" "$tmp/libplant" "$atop"
if check "$atop" "$tmp/fdist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" \
  "$tmp/libplant-new.tar.gz" "$fake/vendor/tehas-adapter.pin"; then
  fail "a second file under libexec of the new package passed the pair check"
fi
grep -q 'stands under libexec' "$tmp/check-err" ||
  fail "the planted libexec file was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
# The flat package is held to the same rule.
rm -rf "$tmp/libplant-o"
mkdir -p "$tmp/libplant-o"
tar -xzf "$tmp/fdist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/libplant-o"
mkdir -p "$tmp/libplant-o/libexec"
printf 'sneaky\n' >"$tmp/libplant-o/libexec/tehas-sneaky"
repack "$tmp/libplant-o-old.tar.gz" "$tmp/libplant-o"
if check "$atop" "$tmp/libplant-o-old.tar.gz" \
  "$tmp/fdist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" "$fake/vendor/tehas-adapter.pin"; then
  fail "a second file under libexec of the flat package passed the pair check"
fi
grep -q 'stands under libexec' "$tmp/check-err" ||
  fail "the planted libexec file of the flat package was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
# The known pinned files still pass: the front the pins name stands under
# libexec of the new package, and its pair is not refused.
check "$atop" "$tmp/fdist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" \
  "$tmp/fdist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" "$fake/vendor/tehas-adapter.pin" ||
  fail "the pair with its pinned front was refused: $(tr '\n' ' ' <"$tmp/check-err")"
# The pair check also tells a pinned file MISSING from one package
# (tehas-app/tehas-industry#3106): the pair walks drop the known entries
# by name, so only the weighing of the members can speak, and it names
# what it misses. A pinned member taken out of the old package's tar is
# refused by name, and likewise one taken out of the new package's
# adapter folder.
rm -rf "$tmp/missing" "$tmp/missing-tar"
mkdir -p "$tmp/missing" "$tmp/missing-tar"
tar -xzf "$tmp/adist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/missing"
tar -xf "$tmp/missing/industry-adapter-files" -C "$tmp/missing-tar"
rm "$tmp/missing-tar/tehas-adapter"
tar --owner=0 --group=0 --numeric-owner --format=ustar --no-recursion \
  -cf "$tmp/missing/industry-adapter-files" -C "$tmp/missing-tar" \
  adapter/adapter.wasm adapter/dist/operations.json adapter/dist/routes.json
repack "$tmp/missing-old.tar.gz" "$tmp/missing"
if check "$atop" "$tmp/missing-old.tar.gz" \
  "$tmp/adist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" "$fake/vendor/tehas-adapter.pin"; then
  fail "a pinned member missing from the old package's tar passed the pair check"
fi
grep -q 'the tar holds no tehas-adapter' "$tmp/check-err" ||
  fail "the member missing from the tar was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
rm -rf "$tmp/missingf"
mkdir -p "$tmp/missingf"
tar -xzf "$tmp/adist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/missingf"
rm "$tmp/missingf/$atop/adapter/tehas-adapter"
repack "$tmp/missingf-new.tar.gz" "$tmp/missingf" "$atop"
if check "$atop" "$tmp/adist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" \
  "$tmp/missingf-new.tar.gz" "$fake/vendor/tehas-adapter.pin"; then
  fail "a pinned member missing from the new package's adapter folder passed the pair check"
fi
grep -q 'the adapter folder holds no tehas-adapter' "$tmp/check-err" ||
  fail "the member missing from the adapter folder was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
# The front's member likewise: the pair check is told the front's pin and
# refuses the new package that carries no front, as it refuses a front
# carried under libexec of the flat package, which never carries one.
rm -rf "$tmp/missingr"
mkdir -p "$tmp/missingr"
tar -xzf "$tmp/fdist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/missingr"
rm "$tmp/missingr/$atop/libexec/front/tehas-front"
repack "$tmp/missingr-new.tar.gz" "$tmp/missingr" "$atop"
if check "$atop" "$tmp/fdist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" \
  "$tmp/missingr-new.tar.gz" "$fake/vendor/tehas-adapter.pin" "$fake/vendor/tehas-front.pin"; then
  fail "a new package missing its pinned front passed the pair check"
fi
grep -q 'it carries no libexec/front/tehas-front' "$tmp/check-err" ||
  fail "the front missing from the new package was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"
rm -rf "$tmp/frontflat"
mkdir -p "$tmp/frontflat/libexec/front"
tar -xzf "$tmp/fdist/industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" -C "$tmp/frontflat"
cp "$tmp/fx/$atop/libexec/front/tehas-front" "$tmp/frontflat/libexec/front/tehas-front"
repack "$tmp/frontflat-old.tar.gz" "$tmp/frontflat"
if check "$atop" "$tmp/frontflat-old.tar.gz" \
  "$tmp/fdist/tehas-industry-v9.9.9-alpha.1-linux-x86_64.tar.gz" "$fake/vendor/tehas-adapter.pin" "$fake/vendor/tehas-front.pin"; then
  fail "a front carried under libexec of the flat package passed the pair check"
fi
grep -q 'the flat package carries' "$tmp/check-err" ||
  fail "the front in the flat package was refused for another reason: $(tr '\n' ' ' <"$tmp/check-err")"

# The pins, asked before the tag was made (AGENTS.md, "Releasing industry")
# and again here, since a patch can come out in between.
(cd "$root" && cargo run -q -p xtask --locked -- pins) ||
  fail "the check of the pins did not pass, for the reason above"

echo "pack-release: ok"
