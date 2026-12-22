#!/usr/bin/env bash
# Builds the app for the simulator and photographs its screens into app/build/screenshots.
# Needs a Mac with Xcode and the output of build-core.sh.
set -euo pipefail
cd "$(dirname "$0")/../app"

xcodebuild -project Trazada.xcodeproj -target Trazada -configuration Debug -sdk iphonesimulator \
  -arch arm64 SYMROOT="$PWD/build" CODE_SIGNING_ALLOWED=NO -quiet

phone=$(xcrun simctl list devices available | grep -m1 -E 'iPhone [0-9]+ Pro \(' | grep -oE '[0-9A-F-]{36}')
app=io.github.apenalba.trazada
xcrun simctl bootstatus "$phone" -b
xcrun simctl install "$phone" build/Debug-iphonesimulator/Trazada.app

shoot() {
  xcrun simctl terminate "$phone" "$app" 2>/dev/null || true
  xcrun simctl launch "$phone" "$app" -AppleLanguages "($2)" -screen "$1"
  sleep 6
  xcrun simctl io "$phone" screenshot "build/screenshots/$1-$2-$3.png"
}

mkdir -p build/screenshots
xcrun simctl location "$phone" set 49.6117,6.1319
shoot welcome es light
xcrun simctl privacy "$phone" grant location-always "$app"
for screen in main search trip settings test; do shoot "$screen" es light; done
shoot main en light
xcrun simctl ui "$phone" appearance dark
for screen in main trip test; do shoot "$screen" es dark; done
