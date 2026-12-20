#!/usr/bin/env bash
# Pack one architecture of a release: the programs and the workshop's
# skills in the two tarballs of one staged folder, each with its sha256
# file named as the release has it. The old package is the flat one 2.0
# and 2.1 read: the programs at its root, the skills beside them. The new
# one carries the repository's name and exactly one top folder of it,
# tehas-industry-<tag>/: VERSION, COMMIT and LICENSE at its top, what a
# person runs in bin/, the skills, and the adapter host's files in
# adapter/. The rows of the kind gone, and the one uncompressed adapter
# tar, go into the old package alone; the adapter folder, VERSION, COMMIT
# and LICENSE into the new one alone. Both tarballs are read back, as the
# signing will see them, and refused together unless they hold the same
# members with the same kinds, modes and bytes, unless every member of
# the new package lives under the one top folder and nowhere else, unless
# each adapter member answers to the pin, and unless every file under
# libexec of either package is one the pins name: the front member of the
# front's pin and the files of the adapter pin, and no other
# (tehas-app/tehas-industry#3106): the byte check of the release job
# (design record DS10, sections 3.3 and 6). The readers of a
# release never mix the shapes; the pack writes both, for every tag, and
# says nothing about which one a tag has.
#
#   scripts/pack-release.sh TAG DIST ARCH INDUSTRY GATEWAY WORKSHOP MCP MILLWRIGHT FLEET TEHAS [FRONT]
#   scripts/pack-release.sh --check TOP OLD NEW [PIN [FRONT-PIN]]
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
# adapter tar to the old package and the same members as the new package's
# adapter folder. "-" leaves both out, which is how a build without a
# factory tarball says so.
# FRONT is the factory's release tarball the front's pin names: the member
# libexec/front/tehas-front of it is compared with vendor/tehas-front.pin
# here, and stands in the new package under libexec/front, so the release
# carries the front its pin names (tehas-app/tehas-industry#3101). The
# host compares the member with the pin again before the link stands. "-"
# leaves it out, as TEHAS does the adapter files.
# The programs packed are the ones crates/industry/src/release-programs
# lists, which the upgrade reads too: a program staged here and not in the
# list, or listed and not staged, stops the pack.
# The skills are the ones crates/industry/src/workshop-skills lists, from
# skills/, under skills/ in each package. The signature is the release
# workflow's.
# --check answers for a pair without packing anything: TOP is the one
# folder the new package holds all of under, OLD and NEW name the two
# tarballs, and PIN is vendor/tehas-adapter.pin when the release carries
# adapter files. scripts/pack-release_test.sh uses it to refuse a pair
# the pack itself would never write.
#
# Exit: 0 packed, 64 a bad argument, 1 a failure.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cleanup=()
pair_open=0
trap 'rm -rf "${cleanup[@]}"' EXIT

refuse() { # why
  echo "pack-release: $1" >&2
}

# The pair check, run by the pack on its own output and by --check on any
# pair: the two tarballs, read back as the signing will see them. The
# paths are weighed as the strict walk of the readers weighs them: plain
# parts only, and no name of more than the 100 bytes its 100-byte name
# field reads, the top folder and all.
checked_pair() { # <top> <old> <new> [pin] [front-pin]
  local top=$1 old=$2 new=$3 pin=${4:-} fpin=${5:-}
  local od nd drop od_keep nd_keep tv_o tv_n new_list old_list gone n p np f
  local lib_known lib_keep lib_words
  od=$(mktemp -d) nd=$(mktemp -d)
  drop=$(mktemp) od_keep=$(mktemp) nd_keep=$(mktemp)
  tv_o=$(mktemp) tv_n=$(mktemp)
  new_list=$(mktemp) old_list=$(mktemp)
  lib_known=$(mktemp) lib_keep=$(mktemp)
  cleanup+=("$od" "$nd" "$drop" "$od_keep" "$nd_keep" "$tv_o" "$tv_n" "$new_list" "$old_list" \
    "$lib_known" "$lib_keep")

  # What may stand under libexec in either package: the files the pins
  # name, the front's member beside the adapter pin's files, with the
  # folders that hold them. No other file stands under libexec unseen
  # (tehas-app/tehas-industry#3106). The listing forms carry a folder
  # with its trailing slash, and the words are the same names without it,
  # for the walks of the kinds and modes.
  {
    printf 'libexec/front/tehas-front\n'
    [ -z "$pin" ] || sed -n 's#^file [0-9a-f]* \(libexec/.*\)$#\1#p' "$pin"
  } >"$lib_known"
  while IFS= read -r f; do
    printf '%s\n%s/\n' "$f" "$f"
    p=$f
    while [ "${p%/*}" != "$p" ]; do
      p=${p%/*}
      printf '%s\n%s/\n' "$p" "$p"
    done
  done <"$lib_known" >"$lib_keep"
  lib_words=$(sed 's#/$##' "$lib_keep" | LC_ALL=C sort -u | tr '\n' ' ')

  # The strict walk of the pack: every member of the new package lives
  # under the one top folder and nowhere else, with no empty, dot or
  # dot-dot part and no name the walk refuses. The lister's own status
  # is weighed before its listing is read, and the listing stands in a
  # file: errexit and pipefail never see a process substitution's
  # status, so a corrupt archive whose listing dies would otherwise
  # leave the walk zero members to pass on.
  if ! LC_ALL=C tar -tzf "$new" >"$new_list"; then
    refuse "$new: the archive lister failed on it"
    return 1
  fi
  while IFS= read -r n; do
    case $n in
      "$top"|"$top"/*) ;;
      *) refuse "$new: $n is not $top or under $top/: every member of the new package lives under the one top folder"
         return 1 ;;
    esac
    case $n in
      *//*|*/.|*/..|.|..|*/./*|*/../*) refuse "$new: $n carries an empty, dot or dot-dot part"
                          return 1 ;;
    esac
    if [ "${#n}" -gt 100 ]; then
      refuse "$new: $n is longer than the 100 bytes the strict walk reads"
      return 1
    fi
    if [ "$n" != "$top" ]; then
      p=${n#"$top"/}
      case $p in
        libexec | libexec/*) grep -qxF "$p" "$lib_keep" ||
          { refuse "$new: $p stands under libexec, which no pin names"
            return 1; } ;;
      esac
    fi
  done <"$new_list"
  if ! LC_ALL=C tar -tzf "$old" >"$old_list"; then
    refuse "$old: the archive lister failed on it"
    return 1
  fi
  while IFS= read -r n; do
    case $n in
      /*|*//*|*/.|*/..|.|..|*/./*|*/../*) refuse "$old: $n is not a plain path the walk reads"
                             return 1 ;;
    esac
    if [ "${#n}" -gt 100 ]; then
      refuse "$old: $n is longer than the 100 bytes the strict walk reads"
      return 1
    fi
    case $n in
      libexec | libexec/*) grep -qxF "$n" "$lib_keep" ||
        { refuse "$old: $n stands under libexec, which no pin names"
          return 1; } ;;
    esac
  done <"$old_list"

  # The front's member, when the front pin is given (tehas-app/
  # tehas-industry#3106): it stands in the new package alone. Its absence
  # there is refused by its name, as is any front carried under libexec
  # of the flat shape, which never carries one.
  if [ -n "$fpin" ] && grep -q '^file [0-9a-f]* libexec/front/tehas-front$' "$fpin"; then
    grep -qxF "$top/libexec/front/tehas-front" "$new_list" || {
      refuse "$new: it carries no libexec/front/tehas-front, which the front pin names"
      return 1
    }
    while IFS= read -r n; do
      case $n in
        libexec/front/tehas-front | libexec/front | libexec/front/)
          refuse "$old: the flat package carries $n, which stands in the new package alone"
          return 1 ;;
      esac
    done <"$old_list"
  fi

  # The members each package may hold beside the other: the old keeps the
  # rows of the kind gone and the one tar in place of the adapter folder,
  # the new keeps VERSION, COMMIT and LICENSE at its top, the bin folder
  # itself, and the adapter folder the old holds as a tar. Under libexec
  # the walks have left only the files the pins name, and those the keep
  # lists drop by name, never the whole tree.
  gone=$(sed -n 's/^\([^ ]*\) gone$/\1/p' "$root/crates/industry/src/release-programs")
  {
    printf 'industry-adapter-files\n'
    [ -z "$gone" ] || printf '%s\n' $gone
  } >"$drop"

  tar -tzf "$old" | grep -vxFf "$drop" | grep -vxFf "$lib_keep" | LC_ALL=C sort >"$od_keep" || true
  tar -tzf "$new" |
    sed -e "\#^$top/*\$#d" -e "s#^$top/##" -e '\#^bin/*$#d' -e 's#^bin/##' |
    grep -vxE 'VERSION|COMMIT|LICENSE|^adapter(/.*)?$|^$' |
    grep -vxFf "$lib_keep" | LC_ALL=C sort >"$nd_keep" || true
  if ! cmp -s "$od_keep" "$nd_keep"; then
    refuse "$old and $new do not hold the same members: $(diff "$od_keep" "$nd_keep" | tr '\n' ' ')"
    return 1
  fi

  # Path, kind, mode and size, entry by entry, so a double entry shows.
  LC_ALL=C tar -tvzf "$old" --numeric-owner |
    gone="$gone" known="$lib_words" awk '
      BEGIN { split(ENVIRON["gone"], g, " "); drop["industry-adapter-files"] = 1; drop[""] = 1
              for (i in g) drop[g[i]] = 1
              split(ENVIRON["known"], k, " "); for (i in k) known[k[i]] = 1 }
      { p = $6; q = p; sub(/\/$/, "", q)
        if (q in known) next
        if (!(p in drop)) print $1, $3, p }' |
    LC_ALL=C sort >"$tv_o"
  LC_ALL=C tar -tvzf "$new" --numeric-owner |
    top="$top" known="$lib_words" awk '
      BEGIN { split(ENVIRON["known"], k, " "); for (i in k) known[k[i]] = 1 }
      { p = $6; sub("^" ENVIRON["top"] "/?", "", p); sub("^bin/", "", p)
        q = p; sub(/\/$/, "", q)
        if (p == "" || p == "bin" || p == "VERSION" || p == "COMMIT" ||
            p == "LICENSE" || p == "adapter" || p ~ /^adapter\// ||
            q in known) next
        print $1, $3, p }' |
    LC_ALL=C sort >"$tv_n"
  if ! cmp -s "$tv_o" "$tv_n"; then
    refuse "$old and $new do not hold the same kinds and modes: $(diff "$tv_o" "$tv_n" | tr '\n' ' ')"
    return 1
  fi

  # The bytes of each shared member. A program stands at the root of the
  # old package and in bin/ of the new one; nothing else is flat.
  tar -xzf "$old" -C "$od"
  tar -xzf "$new" -C "$nd"
  while IFS= read -r p; do
    case $p in */) continue ;; esac
    case $p in
      industry*) np=$top/bin/$p ;;
      *) np=$top/$p ;;
    esac
    if ! cmp -s "$od/$p" "$nd/$np"; then
      refuse "$p differs between the two packages"
      return 1
    fi
  done <"$od_keep"

  # The adapter host's files: the one tar of the old package, the adapter
  # folder of the new, and the pin all say the same thing, or neither
  # package carries any.
  if [ -n "$pin" ]; then
    if [ ! -f "$od/industry-adapter-files" ]; then
      refuse "$old holds no industry-adapter-files, which the pack adds with a pin"
      return 1
    fi
    local td f hash got
    td=$(mktemp -d)
    cleanup+=("$td")
    tar -xf "$od/industry-adapter-files" -C "$td"
    while IFS= read -r f; do
      [ -n "$f" ] || continue
      hash=$(sed -n "s#^file \([0-9a-f]*\) libexec/$f\$#\1#p" "$pin")
      if [ -z "$hash" ]; then
        refuse "the pin names no file line for libexec/$f"
        return 1
      fi
      if [ ! -f "$td/$f" ]; then
        refuse "$old: the tar holds no $f, which the pin names"
        return 1
      fi
      if [ ! -f "$nd/$top/adapter/$f" ]; then
        refuse "$new: the adapter folder holds no $f, which the pin names"
        return 1
      fi
      if ! cmp -s "$td/$f" "$nd/$top/adapter/$f"; then
        refuse "$f differs between the old package's tar and the new package's adapter folder"
        return 1
      fi
      got=$(sha256sum "$td/$f" | cut -d' ' -f1)
      if [ "$got" != "$hash" ]; then
        refuse "$old: the tar's $f is $got, the pin says $hash"
        return 1
      fi
    done < <(sed -n 's#^file [0-9a-f]* libexec/##p' "$pin")
    # Nothing else in either place: the tar holds no member the pin does
    # not name, and the adapter folder no file the tar lacks.
    while IFS= read -r f; do
      case $f in */) continue ;; esac
      if ! sed -n 's#^file [0-9a-f]* libexec/##p' "$pin" | grep -qxF "$f"; then
        refuse "$old: the tar holds $f, which the pin names no file line for"
        return 1
      fi
    done < <(tar -tf "$od/industry-adapter-files")
    while IFS= read -r f; do
      case $f in */) continue ;; esac
      rel=${f#"$top/adapter/"}
      if [ ! -f "$td/$rel" ]; then
        refuse "$new: the adapter folder holds $rel, which the tar lacks"
        return 1
      fi
    done < <(tar -tzf "$new" | sed -n "\#^$top/adapter/#p")
  else
    if [ -e "$od/industry-adapter-files" ]; then
      refuse "$old holds an industry-adapter-files although no pin was given"
      return 1
    fi
    if [ -d "$nd/$top/adapter" ]; then
      refuse "$new holds an adapter folder although no pin was given"
      return 1
    fi
  fi
  return 0
}

# The release job's own check of a pair, for scripts/pack-release_test.sh
# to run on a pair the pack itself would never write.
if [ "${1:-}" = "--check" ]; then
  LC_ALL=C
  if [ $# -eq 4 ] || [ $# -eq 5 ] || [ $# -eq 6 ]; then
    checked_pair "$2" "$3" "$4" "${5:-}" "${6:-}"
    exit 0
  fi
  echo "usage: scripts/pack-release.sh --check TOP OLD NEW [PIN [FRONT-PIN]]" >&2
  exit 64
fi

[ $# -eq 10 ] || [ $# -eq 11 ] || {
  echo "usage: scripts/pack-release.sh TAG DIST ARCH INDUSTRY GATEWAY WORKSHOP MCP MILLWRIGHT FLEET TEHAS [FRONT]" >&2
  exit 64
}
tag=$1 dist=$2 arch=$3
# A release or a pre-release, the shape release.yml takes.
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.(0|[1-9][0-9]*))?$ ]] || { echo "not a release tag: $tag" >&2; exit 64; }
case $arch in x86_64 | aarch64) ;; *) echo "not an architecture: $arch" >&2; exit 64 ;; esac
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
LC_ALL=C

stage=$(mktemp -d)
cleanup+=("$stage")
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
# The rows of the kind gone go into the old package alone: an older
# industry's upgrade installs them by name, the new shape runs without
# them.
gone_rows=$(sed -n 's/^\([^ ]*\) gone$/\1/p' "$root/crates/industry/src/release-programs")
# The adapter host's program and component, from the factory's tarball the
# pin names. The tar is the old package's one copy, uncompressed; the same
# members stand in the new package's adapter folder, where a host reads
# them without a tar. Each member is compared with the pin here, so
# a tarball that is not the pinned one stops the pack.
pin=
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
  unpack=$(mktemp -d)
  cleanup+=("$unpack")
  tar -xzf "${10}" -C "$unpack"
  # The factory names the package's one top folder after the release,
  # without the file's architecture ending, so the pack reads the folder
  # from the package itself, the way the vendoring pull reads these
  # tarballs: one top folder of its own name, the pinned members under
  # it. A package with no single top folder is refused here.
  top=$(ls -A "$unpack")
  [ -n "$top" ] && [ "$(printf '%s\n' "$top" | wc -l)" -eq 1 ] &&
    [ -d "$unpack/$top" ] ||
    { echo "$release: its package holds no one top folder" >&2; exit 1; }
  # Each member against its pin line, and no member of the pin missing.
  for f in $members; do
    hash=$(sed -n "s#^file \([0-9a-f]*\) libexec/$f\$#\1#p" "$root/vendor/tehas-adapter.pin")
    [ -n "$hash" ] || { echo "the pin names no file line for libexec/$f" >&2; exit 1; }
    [ -f "$unpack/$top/libexec/$f" ] || { echo "$release: no libexec/$f inside it" >&2; exit 1; }
    got=$(sha256sum "$unpack/$top/libexec/$f" | cut -d' ' -f1)
    [ "$got" = "$hash" ] || { echo "$release: libexec/$f is $got, the pin says $hash" >&2; exit 1; }
  done
  tarmembers=()
  tarroot=$unpack/tarroot
  mkdir -p "$tarroot"
  for f in $members; do
    d="$tarroot/$(dirname "$f")"
    [ "$d" = "$tarroot" ] || mkdir -p "$d"
    cp "$unpack/$top/libexec/$f" "$tarroot/$f"
    tarmembers+=("$f")
  done
  # The new package's adapter folder: the same members and no other file of
  # the factory's libexec, which holds programs of its own beside them.
  cp -R "$tarroot" "$stage/adapter"
  # The one uncompressed tar the old package carries: no compression, so
  # the bytes of each member read back as they were packed. The members in
  # a sorted order, so the pack of a commit is the bytes of that commit.
  order=$(printf '%s\n' "${tarmembers[@]}" | LC_ALL=C sort)
  tar --owner=0 --group=0 --numeric-owner --format=ustar --no-recursion \
    -cf "$stage/industry-adapter-files" -C "$tarroot" $order
  pin=$root/vendor/tehas-adapter.pin
fi
# The front of the pinned tehas release (tehas-app/tehas-industry#3101):
# the member of the factory's tarball the front's pin names, compared with
# the pin here, and carried in the new package so the release holds the
# front its pin names. The host compares the member with the pin again
# before the link stands.
if [ "${11:-}" != "" ] && [ "${11}" != "-" ]; then
  fpin=$root/vendor/tehas-front.pin
  ftag=$(sed -n 's/^tag //p' "$fpin")
  [ -n "$ftag" ] || { echo "$fpin names no tag" >&2; exit 1; }
  fhash=$(sed -n "s#^file \([0-9a-f]*\) libexec/front/tehas-front\$#\1#p" "$fpin")
  [ -n "$fhash" ] || { echo "$fpin names no file line for libexec/front/tehas-front" >&2; exit 1; }
  ftar=tehas-$ftag-linux-x86_64.tar.gz
  [ "$(basename "${11}")" = "$ftar" ] || {
    echo "$(basename "${11}") is not the pinned front tarball $ftar" >&2; exit 1;
  }
  funpack=$(mktemp -d)
  cleanup+=("$funpack")
  tar -xzf "${11}" -C "$funpack"
  ftop=$(ls -A "$funpack")
  [ -n "$ftop" ] && [ "$(printf '%s\n' "$ftop" | wc -l)" -eq 1 ] &&
    [ -d "$funpack/$ftop" ] ||
    { echo "$ftar: its package holds no one top folder" >&2; exit 1; }
  [ -f "$funpack/$ftop/libexec/front/tehas-front" ] || {
    echo "$ftar: no libexec/front/tehas-front inside it" >&2; exit 1;
  }
  got=$(sha256sum "$funpack/$ftop/libexec/front/tehas-front" | cut -d' ' -f1)
  [ "$got" = "$fhash" ] || {
    echo "$ftar: libexec/front/tehas-front is $got, the pin says $fhash" >&2; exit 1;
  }
  mkdir -p "$stage/libexec/front"
  install -m 0755 "$funpack/$ftop/libexec/front/tehas-front" "$stage/libexec/front/tehas-front"
fi
# Which skills these are, so a shift can say so.
git -C "$root" rev-parse HEAD >"$stage/skills/COMMIT"
mkdir -p "$dist"

# The old package, flat as 2.0 and 2.1 read it: every row of
# release-programs at the root, the skills beside them, and the one
# adapter tar when there is one. The adapter folder is not its shape.
old_name=industry-$tag-linux-$arch.tar.gz
packed=$programs
[ -f "$stage/industry-adapter-files" ] && packed="$packed industry-adapter-files"
# Owned by root and not writable by others whatever the checkout's umask,
# as they land on the host.
tar --owner=0 --group=0 --numeric-owner --mode='u+rwX,go+rX,go-w' --sort=name \
  -czf "$dist/$old_name" -C "$stage" $packed skills

# The new package, of the repository's name and one top folder of it: the
# programs in bin/, the gone rows left out, VERSION, COMMIT and LICENSE at
# the top, the skills, and the adapter folder in place of the one tar.
top=tehas-industry-$tag
new_name=$top-linux-$arch.tar.gz
newstage=$(mktemp -d)
cleanup+=("$newstage")
mkdir -p "$newstage/$top/bin"
printf '%s\n' "$tag" >"$newstage/$top/VERSION"
cp "$stage/skills/COMMIT" "$newstage/$top/COMMIT"
install -m 0644 "$root/LICENSE" "$newstage/$top/LICENSE"
for p in $programs; do
  printf '%s\n' $gone_rows | grep -qxF "$p" && continue
  cp "$stage/$p" "$newstage/$top/bin/$p"
done
cp -R "$stage/skills" "$newstage/$top/skills"
[ -d "$stage/adapter" ] && cp -R "$stage/adapter" "$newstage/$top/adapter"
[ -d "$stage/libexec" ] && cp -R "$stage/libexec" "$newstage/$top/libexec"
tar --owner=0 --group=0 --numeric-owner --mode='u+rwX,go+rX,go-w' --sort=name \
  -czf "$dist/$new_name" -C "$newstage" "$top"

# Read both back as the signing will see them, and leave neither when the
# pair does not hold what it must. The call stands alone on its line: in
# an if test or a || list the shell ignores errexit within the function,
# and a command that fails inside the check would then go on instead of
# stopping it. Called plain, the check stops at its first failing
# command, and no later command can speak over a refusal. The trap
# below takes both tarballs out when the check does not hold, and ends
# the run at 1, which is a failure's exit.
pair_open=1
trap 'rm -rf "${cleanup[@]}"
      if [ "$pair_open" = 1 ]; then
        rm -f "$dist/$old_name" "$dist/$new_name"
        exit 1
      fi' EXIT
checked_pair "$top" "$dist/$old_name" "$dist/$new_name" "$pin" "${fpin:-}"
pair_open=0
trap 'rm -rf "${cleanup[@]}"' EXIT
(cd "$dist" && sha256sum "$old_name" >"$old_name.sha256" && sha256sum "$new_name" >"$new_name.sha256")
echo "$dist/$old_name"
echo "$dist/$new_name"
