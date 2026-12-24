#!/usr/bin/env bash
# Writes the source that SideStore and AltStore read to offer an update.
# Usage: altstore-source.sh <tag> <Mapache.ipa>
set -euo pipefail
info="$(dirname "$0")/../app/Info.plist"

# SideStore refuses an update whose version is not the one inside the app.
about() {
  unzip -p "$ipa" 'Payload/*.app/Info.plist' |
    python3 -c 'import plistlib, sys; print(plistlib.loads(sys.stdin.buffer.read())[sys.argv[1]])' "$1"
}
ipa=$2
version=$(about CFBundleShortVersionString)
if [ "$1" != "v$version" ]; then
  echo "the tag is $1 and the app says $version" >&2
  exit 1
fi

usage() { grep -A1 "<key>$1</key>" "$info" | sed -n 's|.*<string>\(.*\)</string>|\1|p'; }

jq -n \
  --arg version "$version" \
  --arg build "$(about CFBundleVersion)" \
  --arg url "https://github.com/APenalba/mapache/releases/download/$1/Mapache.ipa" \
  --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --argjson size "$(stat -c %s "$ipa")" \
  --arg sha256 "$(sha256sum "$ipa" | cut -d' ' -f1)" \
  --arg system "$(about MinimumOSVersion)" \
  --arg always "$(usage NSLocationAlwaysAndWhenInUseUsageDescription)" \
  --arg in_use "$(usage NSLocationWhenInUseUsageDescription)" \
  --arg bluetooth "$(usage NSBluetoothAlwaysUsageDescription)" \
  '{
    name: "Mapache",
    identifier: "io.github.apenalba.mapache.source",
    apps: [{
      name: "Mapache",
      bundleIdentifier: "io.github.apenalba.mapache",
      developerName: "APenalba",
      subtitle: "Navigation on the dash of a Yamaha MT-07",
      localizedDescription: "Draws its own map on the dash of the motorcycle, with the phone locked in your pocket.",
      iconURL: "https://raw.githubusercontent.com/APenalba/mapache/main/app/Mapache/Assets.xcassets/AppIcon.appiconset/icon.png",
      versions: [{
        version: $version, buildVersion: $build, date: $date, downloadURL: $url,
        size: $size, sha256: $sha256, minOSVersion: $system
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
