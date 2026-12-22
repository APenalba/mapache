#!/usr/bin/env bash
# Builds a part of the map: build-map.sh <area> <output>
# `luxembourg` is the file inside the app. The other areas are folders of blocks the app downloads.
# Each needs every extract that touches it, 1.4 to 4 GB, kept in $TRAZADA_CACHE (default ~/.cache/trazada).
set -euo pipefail
area=${1:?area}
out=$(realpath "${2:?output}")
cd "$(dirname "$0")/.."
cache=${TRAZADA_CACHE:-$HOME/.cache/trazada}
mkdir -p "$cache/osm" "$cache/cameras"

# The bounds of blocks end on lines between blocks (zoom 9 of the web map), so no block is in two areas.
case $area in
  luxembourg)
    bounds=5.0,48.9,7.4,50.32
    regions="luxembourg belgium france/lorraine france/champagne-ardenne france/alsace
      germany/saarland germany/rheinland-pfalz" ;;
  iberia)
    bounds=-9.8,35.9,4.9,44.0
    regions="spain portugal andorra france/aquitaine france/midi-pyrenees
      france/languedoc-roussillon france/provence-alpes-cote-d-azur" ;;
  provence)
    bounds=5.0,41.3,9.7,44.0
    regions="france/languedoc-roussillon france/provence-alpes-cote-d-azur france/corse" ;;
  france-south)
    bounds=-2.0,44.2,8.4,46.5
    regions="france/aquitaine france/midi-pyrenees france/languedoc-roussillon france/limousin
      france/provence-alpes-cote-d-azur france/rhone-alpes france/auvergne france/centre
      france/poitou-charentes france/pays-de-la-loire france/bourgogne france/franche-comte" ;;
  france-west)
    bounds=-5.5,46.6,2.0,51.1
    regions="france/bretagne france/pays-de-la-loire france/poitou-charentes france/centre
      france/limousin france/basse-normandie france/haute-normandie france/ile-de-france
      france/picardie france/nord-pas-de-calais" ;;
  france-east)
    bounds=2.2,46.6,9.1,51.5
    regions="luxembourg belgium germany/saarland germany/rheinland-pfalz germany/baden-wuerttemberg
      france/nord-pas-de-calais france/picardie france/ile-de-france france/centre france/auvergne
      france/champagne-ardenne france/lorraine france/alsace france/bourgogne france/franche-comte
      france/rhone-alpes" ;;
  *)
    echo "unknown area: $area" >&2
    exit 2 ;;
esac

fetch() {
  [ -f "$2" ] && return
  curl -fsSL --retry 6 --retry-all-errors --connect-timeout 20 -o "$2.part" "$1" && mv "$2.part" "$2"
}

extracts=()
for region in $regions; do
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
ct=$cache/cameras/ct.txt
fetch https://transit.gencat.cat/web/.content/documents/seguretat_viaria/radars.txt "$ct"

output=--blocks
[ "$area" = luxembourg ] && output=--out
cargo run --release -p trazada-mapper --bin trazada-mapper -- --bounds "$bounds" --date "$(date +%Y%m%d)" \
  "$output" "$out" --cameras-lu "$lu" --cameras-fr "$fr" --cameras-ct "$ct" "${extracts[@]}"
