#!/usr/bin/env bash
# Builds the app for the simulator and photographs its screens into app/build/screenshots.
# Needs a Mac with Xcode and the output of build-core.sh.
set -euo pipefail
cd "$(dirname "$0")/../app"

# The simulator sometimes stops answering: better a missing picture than a stuck runner.
sim() {
  echo "simctl $*"
  perl -e 'alarm shift; exec @ARGV' "${limit:-40}" xcrun simctl "$@"
}

phone=$(xcrun simctl list devices available | grep -E 'iPhone [0-9]+ Pro \(' | tail -1 | grep -oE '[0-9A-F-]{36}')
app=io.github.apenalba.mapache
sim boot "$phone" || true

xcodebuild -project Mapache.xcodeproj -target Mapache -configuration Debug -sdk iphonesimulator \
  -arch "$(uname -m)" SYMROOT="$PWD/build" CODE_SIGN_IDENTITY=- -quiet

limit=300 sim bootstatus "$phone" -b >/dev/null
until limit=150 sim install "$phone" build/Debug-iphonesimulator/Mapache.app; do
  # A freshly booted simulator may never answer. The job has a time limit of its own.
  sim shutdown "$phone" || true
  limit=300 sim bootstatus "$phone" -b >/dev/null
done

shoot() {
  local locale=es_ES
  [ "$2" = es ] || locale=en_GB
  sim terminate "$phone" "$app" 2>/dev/null || true
  sim launch "$phone" "$app" -AppleLanguages "($2)" -AppleLocale "$locale" -screen "$1" || true
  sleep 5
  # The ground of Apple's map comes from the network.
  case $1 in trip | map | around) sleep 10 ;; esac
  sim io "$phone" screenshot "build/screenshots/$1-$2-$3.png" || true
}

mkdir -p build/screenshots
sim location "$phone" start --speed=8 49.6000,6.1335 49.6117,6.1319 49.6186,6.1418 || true
shoot welcome es light
sim privacy "$phone" grant location-always "$app"
# MapKit takes its time the first time.
sim launch "$phone" "$app" -screen map || true
sleep 45
for screen in main search trip map around settings maps test; do shoot "$screen" es light; done
shoot main en light

# A real trip, with real services and beyond the offline map: left unfinished as if iOS had closed the app at a petrol station.
sim terminate "$phone" "$app" || true
sim location "$phone" start --speed=12 41.3705,2.1440 41.3751,2.1490 41.3826,2.1590 || true
data="$(xcrun simctl get_app_container "$phone" "$app" data)/Library/Application Support"
since_2001=$(($(date +%s) - 978307200))
echo "{\"date\":$since_2001,\"destination\":{\"name\":\"Montserrat\",\"detail\":\"\",\"latitude\":41.5933,\"longitude\":1.8376}}" \
  >"$data/trip.json"
sim launch "$phone" "$app" -AppleLanguages "(es)" -AppleLocale es_ES || true
sleep 25
sim io "$phone" screenshot build/screenshots/ride-es-light.png || true
cp "$data"/log*.txt build/screenshots/ || true

sim ui "$phone" appearance dark
for screen in main trip map test; do shoot "$screen" es dark; done
cp ~/Library/Logs/DiagnosticReports/Mapache* build/screenshots/ 2>/dev/null || true
