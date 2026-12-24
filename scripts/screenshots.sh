#!/usr/bin/env bash
# Builds the app for the simulator and photographs its screens into app/build/screenshots.
# Needs a Mac with Xcode and the output of build-core.sh.
set -euo pipefail
cd "$(dirname "$0")/../app"

# The simulator sometimes stops answering: better a missing picture than a stuck runner.
sim() {
  echo "$((SECONDS / 60))m$((SECONDS % 60))s simctl $*" >&2
  within "${limit:-30}" xcrun simctl "$@"
}
within() { perl -e 'alarm shift; exec @ARGV' "$@"; }
# Whatever is not photographed by then is left out.
is_late() { [ "$SECONDS" -gt 1800 ]; }

phone=$(within 60 xcrun simctl list devices available | grep -E 'iPhone [0-9]+ Pro \(' | tail -1 | grep -oE '[0-9A-F-]{36}')
app=io.github.apenalba.mapache

# Before the simulator starts, which needs the whole machine for itself.
within 600 xcodebuild -project Mapache.xcodeproj -target Mapache -configuration Debug \
  -sdk iphonesimulator -arch "$(uname -m)" SYMROOT="$PWD/build" CODE_SIGN_IDENTITY=- -quiet \
  OTHER_SWIFT_FLAGS='$(inherited) -Xfrontend -warn-long-expression-type-checking=1000' || {
  pgrep -lf swift-frontend | grep -o 'primary-file [^ ]*' || true
  exit 1
}

sim boot "$phone" || true
limit=180 sim bootstatus "$phone" -b >/dev/null || true
for _ in 1 2 3; do
  limit=90 sim install "$phone" build/Debug-iphonesimulator/Mapache.app && installed=yes && break
  # A freshly booted simulator may never answer.
  sim shutdown "$phone" || true
  limit=120 sim bootstatus "$phone" -b >/dev/null || true
done
[ -n "${installed:-}" ] || { echo "The simulator does not answer"; exit 1; }
data="$(sim get_app_container "$phone" "$app" data)/Library/Application Support"

# How often the app has said in its log that it is in front.
shown() { cat "$data"/log*.txt 2>/dev/null | grep -c 'app: on screen' || true; }

shoot() {
  if is_late; then return; fi
  local locale=es_ES before
  [ "$2" = es ] || locale=en_GB
  before=$(shown)
  # In one step: iOS starts the app again by itself when the position moves.
  limit=60 sim launch --terminate-running-process "$phone" "$app" -AppleLanguages "($2)" -AppleLocale "$locale" -screen "$1" || true
  # Two seconds, or twenty when the machine is busy.
  for _ in {1..40}; do
    [ "$(shown)" -le "$before" ] || break
    sleep 1
  done
  sleep 5
  # The ground of Apple's map comes from the network.
  case $1 in home | showing | trip | offline) sleep 8 ;; esac
  sim io "$phone" screenshot "build/screenshots/$1-$2-$3.png" || true
}

mkdir -p build/screenshots
sim location "$phone" start --speed=8 38.7105,-9.1372 38.7139,-9.1395 38.7220,-9.1455 || true
shoot welcome es light
sim spawn "$phone" defaults write "$app" welcomed -bool YES || true
sim privacy "$phone" grant location-always "$app" || true
# MapKit takes its time the first time.
sim launch --terminate-running-process "$phone" "$app" -screen home || true
sleep 30
for screen in home trip settings voice alerts maps connection search-failing; do
  shoot "$screen" es light
done

sim ui "$phone" appearance dark || true
for screen in showing trip settings; do shoot "$screen" es dark; done
sim ui "$phone" appearance light || true

sim ui "$phone" content_size accessibility-extra-extra-extra-large || true
for screen in home trip; do shoot "$screen" es largest; done
sim ui "$phone" content_size large || true

for screen in offline dash search search-found about; do shoot "$screen" es light; done
for screen in settings route log; do shoot "$screen" en light; done

# A real trip, with real services: left unfinished as if iOS had closed the app at a petrol station.
sim terminate "$phone" "$app" || true
sim location "$phone" start --speed=12 38.7105,-9.1372 38.7139,-9.1395 38.7220,-9.1455 || true
since_2001=$(($(date +%s) - 978307200))
echo "{\"date\":$since_2001,\"destination\":{\"name\":\"Cabo da Roca\",\"detail\":\"\",\"latitude\":38.7804,\"longitude\":-9.4989}}" \
  >"$data/trip.json"
sim launch --terminate-running-process "$phone" "$app" -AppleLanguages "(es)" -AppleLocale es_ES || true
sleep 25
sim io "$phone" screenshot build/screenshots/ride-es-light.png || true
cp "$data"/log*.txt build/screenshots/ || true
cp ~/Library/Logs/DiagnosticReports/Mapache* build/screenshots/ 2>/dev/null || true
