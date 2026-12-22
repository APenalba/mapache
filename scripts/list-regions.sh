#!/usr/bin/env bash
# Lists the regions the app can download, from the blocks in the release `map`: list-regions.sh <output>
set -euo pipefail
out=$(realpath "${1:?output file}")
cd "$(dirname "$0")/.."
work=$(mktemp -d)
curl -fsSL --retry 3 -o "$work/index.json" https://download.geofabrik.de/index-v1.json
gh api --paginate repos/APenalba/trazada/releases/tags/map --jq .id |
  xargs -I{} gh api --paginate 'repos/APenalba/trazada/releases/{}/assets?per_page=100' \
    --jq '.[] | "\(.name) \(.size)"' >"$work/files.txt"
cargo run --release -p trazada-mapper --bin regions -- "$work/index.json" "$work/files.txt" >"$out"
