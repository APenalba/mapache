#!/usr/bin/env bash
# Builds app/build/Trazada.ipa with an ad-hoc signature. SideStore signs it again on the phone.
# Needs a Mac with Xcode and the output of build-core.sh.
set -euo pipefail
cd "$(dirname "$0")/../app"

map=Trazada/luxembourg.pack
[ -f "$map" ] || curl -fsSL --retry 3 -o "$map" \
  https://github.com/APenalba/trazada/releases/download/map/luxembourg.pack ||
  echo "::warning::No offline map: the app will be built without it"

xcodebuild -project Trazada.xcodeproj -target Trazada -configuration Release -sdk iphoneos \
  SYMROOT="$PWD/build" CODE_SIGNING_ALLOWED=NO -quiet

rm -rf build/Payload build/Trazada.ipa
mkdir build/Payload
cp -R build/Release-iphoneos/Trazada.app build/Payload/
codesign --force --sign - build/Payload/Trazada.app
(cd build && zip -qry Trazada.ipa Payload)
