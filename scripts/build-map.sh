#!/usr/bin/env bash
# Builds areas of the map: build-map.sh <output folder> <area>...
# The areas are those of tools/mapper/areas.json, or of $MAPACHE_AREAS. What they are made of, up to
# 3 GB each, is kept in $MAPACHE_CACHE (default ~/.cache/mapache). One already in the output folder
# is not built again.
set -euo pipefail
out=$(realpath "${1:?output folder}")
shift
cd "$(dirname "$0")/.."
areas=${MAPACHE_AREAS:-tools/mapper/areas.json}
cache=${MAPACHE_CACHE:-$HOME/.cache/mapache}
mkdir -p "$out" "$cache/osm" "$cache/cameras"
mapper() { ${MAPPER:-cargo run --release -q -p mapache-mapper --} "$@"; }

# fetch <file> <days it is good for> <address>...
fetch() {
  local file=$1 days=$2 url
  shift 2
  [ -n "$(find -L "$file" -mtime "-$days" 2>/dev/null)" ] && return
  for url; do
    # Servers are away for some minutes now and then: 1 s, 2 s, 4 s... up to ten minutes in all.
    if curl -fsSL --retry 9 --retry-max-time 600 --retry-all-errors --connect-timeout 20 \
      -o "$file.part" "$url"; then
      mv "$file.part" "$file"
      return
    fi
  done
  echo "cannot fetch $file" >&2
  return 1
}

for area; do
  [ -f "$out/$area.json" ] && continue
  needs=$(mapper needs "$areas" "$area")
  while read -r kind name urls; do
    case $kind in
      osm)
        fetch "$cache/osm/${name//\//_}.osm.pbf" 20 \
          "https://download.geofabrik.de/$name-latest.osm.pbf" ;;
      # shellcheck disable=SC2086 # several addresses
      cameras) fetch "$cache/cameras/$name" 1 $urls ;;
    esac
  done <<<"$needs"
  mapper build "$areas" "$area" "$(date -u +%Y%m%d%H%M)" "$cache" "$out"
done
