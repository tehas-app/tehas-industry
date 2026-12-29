# shellcheck shell=bash
# Builds pi-rukas in its clone, the folder this runs in, and links it into the user's
# Pi. pi-rukas has no installer of its own from 3.0 on. These are the steps of
# install_rukas in the vendored bootstrap.sh, which a factory's host takes; no sandbox
# image, since no Docker runs in the workshop's container.
set -euo pipefail
dir=$PWD agent=$HOME/.pi/agent
loads=$agent/extensions/pi-rukas
if [ -e "$loads" ] && [ ! -L "$loads" ]; then
  echo "$loads is no link, and Pi has to load pi-rukas from there: move it away, then run sudo industry workshop create again" >&2
  exit 1
fi
# From here to the last line Pi finds no pi-rukas, so it never loads a half of one.
rm -f -- "$loads" .industry-installed
rm -rf -- dist/prompts
PI_ENSEMBLE_BASE=$dir PROMPTS_DIR=$dir/dist/prompts bash build.sh standard
for role in developer explore code-review-specialist; do
  [ -s "dist/prompts/standard/$role.md" ] || { echo "build.sh did not write dist/prompts/standard/$role.md" >&2; exit 1; }
done
(cd extension && bun install --frozen-lockfile && bun run build:aot)
[ -f extension/aot/.built ] || { echo "pi-rukas's extension was not built" >&2; exit 1; }
mkdir -p "$agent/extensions" "$agent/skills"
# A link for each skill of this commit, and none to a skill it no longer has. A folder
# that is no link is industry's own skill or a person's, and stays.
find "$agent/skills" -maxdepth 1 -xtype l -lname "$dir/skill/*" -delete
for skill in "$dir"/skill/*/; do
  skill=${skill%/}
  link=$agent/skills/${skill##*/}
  if [ -d "$link" ] && [ ! -L "$link" ]; then
    echo "$link is a folder, so pi-rukas's skill of that name is not linked"
    continue
  fi
  ln -sfnT -- "$skill" "$link"
done
ln -sfnT -- "$dir/extension/aot" "$loads"
git rev-parse HEAD > .industry-installed
