#!/usr/bin/env bash
# Writes the source that SideStore and AltStore read to offer an update.
# Usage: altstore-source.sh <tag> <Trazada.ipa>
set -euo pipefail
info="$(dirname "$0")/../app/Info.plist"

usage() { grep -A1 "<key>$1</key>" "$info" | sed -n 's|.*<string>\(.*\)</string>|\1|p'; }

jq -n \
  --arg version "${1#v}" \
  --arg url "https://github.com/APenalba/trazada/releases/download/$1/Trazada.ipa" \
  --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --argjson size "$(stat -c %s "$2")" \
  --arg always "$(usage NSLocationAlwaysAndWhenInUseUsageDescription)" \
  --arg in_use "$(usage NSLocationWhenInUseUsageDescription)" \
  --arg bluetooth "$(usage NSBluetoothAlwaysUsageDescription)" \
  '{
    name: "Trazada",
    identifier: "io.github.apenalba.trazada.source",
    apps: [{
      name: "Trazada",
      bundleIdentifier: "io.github.apenalba.trazada",
      developerName: "APenalba",
      subtitle: "Navigation on the dash of a Yamaha MT-07",
      localizedDescription: "Draws its own map on the dash of the motorcycle, with the phone locked in your pocket.",
      iconURL: "https://raw.githubusercontent.com/APenalba/trazada/main/app/Trazada/Assets.xcassets/AppIcon.appiconset/icon.png",
      versions: [{
        version: $version, date: $date, size: $size, downloadURL: $url, minOSVersion: "18.0"
      }],
      appPermissions: {
        entitlements: [],
        privacy: {
          NSLocationAlwaysAndWhenInUseUsageDescription: $always,
          NSLocationWhenInUseUsageDescription: $in_use,
          NSBluetoothAlwaysUsageDescription: $bluetooth
        }
      }
    }],
    news: []
  }'
