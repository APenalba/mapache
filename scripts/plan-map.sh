#!/usr/bin/env bash
# Splits the world in areas again: plan-map.sh. Seldom needed: when an extract has grown a lot, or
# Geofabrik divides a country in another way. Areas that change must all be built again.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
mapper() { ${MAPPER:-cargo run --release -q -p mapache-mapper --} "$@"; }

curl -fsSL --retry 3 -o "$work/index.json" https://download.geofabrik.de/index-v1.json
mapper addresses "$work/index.json" |
  sed 's|.*|url = "https://download.geofabrik.de/&-latest.osm.pbf"\noutput = "/dev/null"|' >"$work/urls"
curl -fsSIL --retry 3 --parallel --parallel-max 2 -K "$work/urls" \
  -w '%{url} %header{content-length}\n' |
  sed -n 's|^https://download.geofabrik.de/\(.*\)-latest.osm.pbf \([0-9]*\)$|\1 \2|p' >"$work/sizes"
mapper plan "$work/index.json" "$work/sizes" >"$work/areas.json"
mv "$work/areas.json" tools/mapper/areas.json
