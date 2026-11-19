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
for p in a b c d e f g h i; do printf '%s\n' "$p" >"$tmp/$p"; done
"$root/scripts/pack-release.sh" v0.0.1 "$tmp/dist" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" "$tmp/h" "$tmp/i" >/dev/null
tarball=$tmp/dist/industry-v0.0.1-linux-x86_64.tar.gz
(cd "$tmp/dist" && sha256sum -c industry-v0.0.1-linux-x86_64.tar.gz.sha256 >/dev/null)
tar -tzf "$tarball" >"$tmp/list"
for p in industry industry-gateway industry-workshop industry-foreman industry-mcp industry-millwright industry-concierge industry-wizard industry-fleet industry-patrol; do
  grep -qx "$p" "$tmp/list" || fail "no $p in the pack"
done
! grep -qx industry-chat "$tmp/list" || fail "the pack still carries industry-chat"
mkdir "$tmp/x"
tar -xzf "$tarball" -C "$tmp/x"
[ "$(cat "$tmp/x/industry-workshop")" = c ] && [ "$(cat "$tmp/x/industry-foreman")" = c ] && [ "$(cat "$tmp/x/industry-mcp")" = d ] &&
  [ "$(cat "$tmp/x/industry-millwright")" = e ] && [ "$(cat "$tmp/x/industry-concierge")" = f ] && [ "$(cat "$tmp/x/industry-wizard")" = g ] &&
  [ "$(cat "$tmp/x/industry-fleet")" = h ] && [ "$(cat "$tmp/x/industry-patrol")" = i ] ||
  fail "the programs are not where they were given"
grep -v '^#' "$root/crates/industry/src/workshop-skills" | grep . | sort >"$tmp/want"
(cd "$tmp/x/skills" && printf '%s\n' *) | grep -vx COMMIT | sort >"$tmp/got"
[ "$(cat "$tmp/x/skills/COMMIT")" = "$(git -C "$root" rev-parse HEAD)" ] ||
  fail "the skills do not name the commit they came from"
cmp -s "$tmp/want" "$tmp/got" || fail "the skills packed are not the workshop's: $(tr '\n' ' ' <"$tmp/got")"
while read -r s; do
  diff -r "$root/skills/$s" "$tmp/x/skills/$s" >/dev/null || fail "skills/$s is not packed as it is"
done <"$tmp/want"
if grep -v '^skills/' "$tmp/list" | grep -vqx 'industry\|industry-gateway\|industry-workshop\|industry-foreman\|industry-mcp\|industry-millwright\|industry-concierge\|industry-wizard\|industry-fleet\|industry-patrol'; then
  fail "the pack has more than the programs and the skills"
fi
for tag in v0.0.1-beta.1 v0.0.1-rc.12; do
  "$root/scripts/pack-release.sh" "$tag" "$tmp/pre" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" "$tmp/h" "$tmp/i" >/dev/null ||
    fail "the pre-release $tag was not packed"
  [ -f "$tmp/pre/industry-$tag-linux-x86_64.tar.gz" ] || fail "the pre-release $tag is not named by its tag"
done
for tag in v0.0.1-beta v0.0.1-beta1 v0.0.1-alpha.1 v0.0.1-rc.01 v0.0.1-dev.1 v0.0.1+build v0.0.1-rc.1.1; do
  if "$root/scripts/pack-release.sh" "$tag" "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" "$tmp/h" "$tmp/i" 2>/dev/null; then
    fail "the tag $tag was packed"
  fi
done
if "$root/scripts/pack-release.sh" 0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" "$tmp/h" "$tmp/i" 2>/dev/null; then
  fail "a tag without v was packed"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" i686 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" "$tmp/h" "$tmp/i" 2>/dev/null; then
  fail "an architecture other than x86_64 and aarch64 was packed"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" 2>/dev/null; then
  fail "a pack without the workshop's programs was made"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" 2>/dev/null; then
  fail "a pack without the concierge was made"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" 2>/dev/null; then
  fail "a pack without the wizard was made"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" 2>/dev/null; then
  fail "a pack without industry-fleet was made"
fi
if "$root/scripts/pack-release.sh" v0.0.1 "$tmp/y" x86_64 "$tmp/a" "$tmp/b" "$tmp/c" "$tmp/d" "$tmp/e" "$tmp/f" "$tmp/g" "$tmp/h" 2>/dev/null; then
  fail "a pack without industry-patrol was made"
fi
echo "pack-release: ok"
