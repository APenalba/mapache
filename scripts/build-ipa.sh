#!/usr/bin/env bash
# Builds app/build/Mapache.ipa with an ad-hoc signature. SideStore signs it again on the phone.
# Needs a Mac with Xcode and the output of build-core.sh.
set -euo pipefail
cd "$(dirname "$0")/../app"

map=Mapache/luxembourg.pack
[ -f "$map" ] || curl -fsSL --retry 3 -o "$map" \
  https://github.com/APenalba/mapache/releases/download/map/luxembourg.pack ||
  echo "::warning::No offline map: the app will be built without it"

xcodebuild -project Mapache.xcodeproj -target Mapache -configuration Release -sdk iphoneos \
  SYMROOT="$PWD/build" CODE_SIGNING_ALLOWED=NO -quiet

rm -rf build/Payload build/Mapache.ipa
mkdir build/Payload
cp -R build/Release-iphoneos/Mapache.app build/Payload/
codesign --force --sign - build/Payload/Mapache.app
(cd build && zip -qry Mapache.ipa Payload)
