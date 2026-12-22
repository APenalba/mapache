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
app=io.github.apenalba.trazada
sim boot "$phone" || true

xcodebuild -project Trazada.xcodeproj -target Trazada -configuration Debug -sdk iphonesimulator \
  -arch arm64 SYMROOT="$PWD/build" CODE_SIGN_IDENTITY=- -quiet

limit=300 sim bootstatus "$phone" -b >/dev/null
until limit=150 sim install "$phone" build/Debug-iphonesimulator/Trazada.app; do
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
  sim io "$phone" screenshot "build/screenshots/$1-$2-$3.png" || true
}

mkdir -p build/screenshots
sim location "$phone" start --speed=8 49.6000,6.1335 49.6117,6.1319 49.6186,6.1418 || true
shoot welcome es light
sim privacy "$phone" grant location-always "$app"
for screen in main search trip settings test; do shoot "$screen" es light; done
shoot main en light
sim ui "$phone" appearance dark
for screen in main trip test; do shoot "$screen" es dark; done
cp ~/Library/Logs/DiagnosticReports/Trazada* build/screenshots/ 2>/dev/null || true
