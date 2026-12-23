#!/usr/bin/env bash
# Makes the app's pictures again from core/images/logo.svg. Needs rsvg-convert and ImageMagick.
set -euo pipefail
cd "$(dirname "$0")/.."

assets=app/Mapache/Assets.xcassets
cp core/images/logo.svg "$assets/Logo.imageset/logo.svg"
# The App Store and iOS refuse an icon with transparency.
rsvg-convert -w 1024 core/images/logo.svg |
  magick - -alpha off -strip "PNG24:$assets/AppIcon.appiconset/icon.png"
