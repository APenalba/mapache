#!/usr/bin/env bash
# Builds the offline map of Luxembourg and what surrounds it: build-map.sh <output file>
# Downloads about 1.4 GB the first time, into $TRAZADA_CACHE (default ~/.cache/trazada).
set -euo pipefail
out=$(realpath "${1:?output file}")
cd "$(dirname "$0")/.."
cache=${TRAZADA_CACHE:-$HOME/.cache/trazada}
mkdir -p "$cache/osm" "$cache/cameras"

fetch() {
  [ -f "$2" ] && return
  curl -fsSL --retry 3 --connect-timeout 20 -o "$2.part" "$1" && mv "$2.part" "$2"
}

extracts=()
for region in luxembourg belgium france/lorraine france/champagne-ardenne france/alsace \
  germany/saarland germany/rheinland-pfalz; do
  file=$cache/osm/$(basename "$region").osm.pbf
  fetch "https://download.geofabrik.de/europe/$region-latest.osm.pbf" "$file"
  extracts+=("$file")
done

# The official server is often down, and the list changes little: a copy will do.
lu=$cache/cameras/lu.geojson
fetch https://data.geoportail.lu/radar "$lu" ||
  fetch https://web.archive.org/web/20260413154914id_/https://data.geoportail.lu/radar "$lu"
fr=$cache/cameras/fr.csv
fetch https://www.data.gouv.fr/api/1/datasets/r/17f7cfd9-a5fe-4b6a-9f5d-3625feaa396e "$fr"

cargo run --release -p trazada-mapper -- --bounds 5.0,48.9,7.4,50.32 --date "$(date +%Y%m%d)" \
  --out "$out" --cameras-lu "$lu" --cameras-fr "$fr" "${extracts[@]}"
