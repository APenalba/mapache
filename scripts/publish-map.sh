#!/usr/bin/env bash
# Publishes the areas in a folder: publish-map.sh <folder> [--force]
# The release holds a file for each area, index.json, which says which ones are in use, and
# regions.json, with what a rider can download. A file stays two days longer than the index names it,
# for the phones that read the index before: they do it once a day.
# An area that lost many of its blocks, roads or cameras keeps its old file, and the script ends with
# an error. --force publishes it.
set -euo pipefail
folder=$(realpath "${1:?folder}")
force=${2:-}
cd "$(dirname "$0")/.."
export GH_REPO=${GH_REPO:-APenalba/mapache}
tag=${MAPACHE_MAP:-map-1} # the number is the format of the files
areas=${MAPACHE_AREAS:-tools/mapper/areas.json}
base=https://github.com/$GH_REPO/releases/download/$tag
mapper() { ${MAPPER:-cargo run --release -q -p mapache-mapper --} "$@"; }
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
mkdir "$work/in" "$work/out"

ls "$folder"/*.json >/dev/null || { echo "nothing to publish" >&2; exit 1; }
gh release view "$tag" >/dev/null 2>&1 ||
  gh release create "$tag" --title "Map of the world" --notes-file docs/map-release.md --latest=false
release=$(gh api "repos/$GH_REPO/releases/tags/$tag" --jq .id)
assets() {
  gh api --paginate "repos/$GH_REPO/releases/$release/assets?per_page=100" \
    --jq '.[] | select(.state == "uploaded") | "\(.name) \(.size) \(.id) \(.created_at)"'
}
id_of() { awk -v name="$1" '$1 == name { print $3 }' <<<"$published"; }
rename() { gh api -X PATCH "repos/$GH_REPO/releases/assets/$1" -f name="$2" --silent; }
published=$(assets)
if ! grep -q '^index.json ' <<<"$published" && grep -q '^new-index.json ' <<<"$published"; then
  # The last publication was cut just before the end.
  rename "$(id_of new-index.json)" index.json
  published=$(assets)
fi

old=-
if grep -q '^index.json ' <<<"$published"; then
  old=$work/old.json
  gh release download "$tag" -p index.json -O "$old"
fi
ln -s "$folder"/*.json "$folder"/*.map "$work/in/"
if [ "$old" != - ]; then
  jq -r '.areas[] | "\(.file) \(.table)"' "$old" | while read -r file table; do
    [ -e "$work/in/$file" ] ||
      curl -fsSL --retry 3 -r "0-$((table - 1))" -o "$work/in/$file" "$base/$file"
  done
fi
curl -fsSL --retry 3 -o "$work/extracts.json" https://download.geofabrik.de/index-v1.json
refused=$(mapper publish "$areas" "$work/extracts.json" "$old" "$work/in" "$work/out" $force)

for file in "$folder"/*.map; do
  jq -e --arg file "$(basename "$file")" 'any(.areas[]; .file == $file)' "$work/out/index.json" >/dev/null ||
    continue
  grep -q "^$(basename "$file") $(stat -c %s "$file") " <<<"$published" ||
    gh release upload "$tag" "$file" --clobber
done
# Uploaded beside the old one, which it then replaces in a moment.
for name in regions.json index.json; do
  mv "$work/out/$name" "$work/out/new-$name"
  gh release upload "$tag" "$work/out/new-$name" --clobber
  before=$(id_of "$name")
  new=$(assets | awk -v name="new-$name" '$1 == name { print $3 }')
  [ -z "$before" ] || gh api -X DELETE "repos/$GH_REPO/releases/assets/$before"
  rename "$new" "$name"
done

named=$(jq -r '.areas[].file' "$work/out/new-index.json" $([ "$old" = - ] || echo "$old"))
recent=$(awk -v since="$(date -u -d '2 days ago' +%FT%TZ)" \
  '$1 ~ /\.map$/ && $4 > since { sub(/-[0-9]+\.map$/, "", $1); print $1 }' <<<"$published")
while read -r name _ id _; do
  [[ $name == *.map ]] && ! grep -qxF "$name" <<<"$named" && ! grep -qxF "${name%-*}" <<<"$recent" &&
    gh api -X DELETE "repos/$GH_REPO/releases/assets/$id"
done <<<"$published" || true
gh release edit "$tag" --notes-file docs/map-release.md >/dev/null
[ -z "$refused" ] || { echo "not published:" "$refused" >&2; exit 1; }
